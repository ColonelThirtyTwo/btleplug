use crate::{
    Error, Result,
    api::{BDAddr, Central, CentralEvent, CentralState, PeripheralProperties, ScanFilter},
    common::adapter_manager::AdapterManager,
    droidplug::{
        PeripheralId,
        android_bluetooth::{
            ArrayList, BluetoothAdapter, BluetoothDevice, BluetoothManager, Context, ParcelUuid,
            SCAN_SETTINGS_CALLBACK_TYPE_ALL_MATCHES, SCAN_SETTINGS_CALLBACK_TYPE_FIRST_MATCH,
            SCAN_SETTINGS_CALLBACK_TYPE_MATCH_LOST, ScanCallback, ScanResult, ScanSettingsBuilder,
            UUID, for_each_with_frame,
        },
        attached_rust_data::{attach_rust_data, get_rust_data},
        peripheral::Peripheral,
    },
};
use async_trait::async_trait;
use futures::stream::Stream;
use jni::{
    Env,
    objects::{JByteArray, JString},
    refs::{Global, Reference},
    sys::{jint, jlong},
    vm::JavaVM,
};
use std::{collections::HashMap, fmt::Debug, pin::Pin, sync::Arc};
use uuid::Uuid;

/// Implementation of [`Central`] using Android's Bluetooth LE API.
#[derive(Clone)]
pub struct Adapter {
    state: Arc<AdapterState>,
    // this java object contains a reference to AdapterState (via `attach_rust_data`)
    // so don't include it in AdapterState to avoid circular references
    scan_callback: Arc<Global<BPScanCallback<'static>>>,
}
pub(super) struct AdapterState {
    name: String,
    j_adapter: Global<BluetoothAdapter<'static>>,
    pub(super) j_context: Global<Context<'static>>,
    am: AdapterManager<crate::platform::Peripheral>,
}

impl Adapter {
    pub(super) fn get<'local>(
        env: &mut Env<'local>,
        ctx: Context<'local>,
    ) -> std::result::Result<Option<Self>, jni::errors::Error> {
        let ctx = ctx.get_application_context(env)?;

        let manager_name = JString::from_jni_str(env, jni::jni_str!("bluetooth"))?;
        let j_manager = ctx.get_system_service(env, manager_name)?;
        let j_manager = BluetoothManager::cast_local(env, j_manager)?;

        let j_adapter = j_manager.get_adapter(env)?;
        if j_adapter.is_null() {
            log::debug!("No bluetooth adapter found");
            return Ok(None);
        }

        let j_adapter = env.new_global_ref(j_adapter)?;
        let name = j_adapter.get_name(env)?;
        let name = name.try_to_string(env)?;

        let j_context = env.new_global_ref(ctx)?;

        let state = Arc::new(AdapterState {
            name,
            j_adapter,
            j_context,
            am: Default::default(),
        });

        let scan_callback = attach_rust_data(env, state.clone(), |env, handle| {
            BPScanCallback::raw_new(env, handle)
        })?;
        let scan_callback = env.new_global_ref(scan_callback)?;

        let this = Self {
            scan_callback: Arc::new(scan_callback),
            state,
        };

        // fill out bonded devices
        // TODO: do this when adapter comes online, otherwise we get an empty list
        let bonds = this.state.j_adapter.get_bonded_devices(env)?;
        let bonds = bonds.iterator(env)?;
        for_each_with_frame(env, 10, bonds, |env, btd| {
            let btd = env.as_cast::<BluetoothDevice>(btd)?;
            let p = Peripheral::new(env, this.state.clone(), &btd)?;
            this.state.am.add_peripheral(p);
            std::result::Result::<(), jni::errors::Error>::Ok(())
        })?;

        Ok(Some(this))
    }

    /// Gets the Java [`BluetoothAdapter`](https://developer.android.com/reference/android/bluetooth/BluetoothAdapter).
    ///
    /// Available for advanced functionality, but modifying it outside of the `Adapter` can
    /// result in unpredictable behavior!
    pub fn java_bluetooth_adapter(&self) -> &jni::objects::JObject<'static> {
        &self.state.j_adapter
    }
}

#[async_trait]
impl Central for Adapter {
    type Peripheral = Peripheral;

    async fn adapter_info(&self) -> crate::Result<String> {
        // TODO: Get information about the adapter.
        Ok(self.state.name.clone())
    }

    async fn events(&self) -> crate::Result<Pin<Box<dyn Stream<Item = CentralEvent> + Send>>> {
        Ok(self.state.am.event_stream())
    }

    async fn start_scan(&self, filter: ScanFilter) -> crate::Result<()> {
        let vm = JavaVM::singleton().unwrap();
        vm.attach_current_thread(|env| {
            let scanner = self.state.j_adapter.get_bluetooth_le_scanner(env)?;
            if scanner.is_null() {
                return Err(crate::Error::RuntimeError("Bluetooth disabled".into()));
            }

            let filters = if filter.services.is_empty() {
                ArrayList::null()
            } else {
                let filter_list =
                    ArrayList::with_capacity(env, filter.services.len().try_into().unwrap())?;
                for uuid in filter.services {
                    let filter_builder =
                        crate::droidplug::android_bluetooth::ScanFilterBuilder::new(env)?;
                    let uuid = UUID::from_rust(env, uuid)?;
                    let uuid = ParcelUuid::from_java_uuid(env, uuid)?;
                    filter_builder.set_service_uuid(env, uuid)?;
                    let filter = filter_builder.build(env)?;
                    filter_list.add(env, filter)?;
                }
                filter_list
            };

            let settings = ScanSettingsBuilder::new(env)?;
            settings.set_callback_type(env, SCAN_SETTINGS_CALLBACK_TYPE_ALL_MATCHES)?;
            let settings = settings.build(env)?;

            log::debug!("Starting scan");
            scanner.start_scan_with_opts(env, filters, settings, &*self.scan_callback)?;
            Ok(())
        })
    }

    async fn stop_scan(&self) -> crate::Result<()> {
        let vm = JavaVM::singleton().unwrap();
        vm.attach_current_thread(|env| {
            // convert to subclasses instead of passing directly due to jni bug
            // https://github.com/jni-rs/jni-rs/issues/773
            let scan_callback = env.new_local_ref(&*self.scan_callback)?;
            let scan_callback = ScanCallback::from(scan_callback);

            let scanner = self.state.j_adapter.get_bluetooth_le_scanner(env)?;
            log::debug!("Stopping scan");
            scanner.stop_scan(env, scan_callback)?;
            Ok(())
        })
    }

    async fn peripherals(&self) -> crate::Result<Vec<Peripheral>> {
        Ok(self.state.am.peripherals())
    }

    async fn peripheral(&self, address: &PeripheralId) -> crate::Result<Peripheral> {
        self.state
            .am
            .peripheral(address)
            .ok_or(Error::DeviceNotFound)
    }

    async fn add_peripheral(&self, address: &PeripheralId) -> crate::Result<Peripheral> {
        let vm = JavaVM::singleton().unwrap();
        vm.attach_current_thread(|env| {
            let address = address.0.to_string();
            let address = env.new_string(address)?;
            let btd = self.state.j_adapter.get_remote_device(env, address)?;
            let p = Peripheral::new(env, self.state.clone(), &btd)?;
            self.state.am.add_peripheral(p.clone());
            Ok(p)
        })
    }

    async fn clear_peripherals(&self) -> Result<()> {
        self.state.am.clear_peripherals();
        Ok(())
    }

    async fn adapter_state(&self) -> crate::Result<CentralState> {
        const STATE_ON: jint = 0x0000000c;
        let vm = JavaVM::singleton().unwrap();
        vm.attach_current_thread(|env| match self.state.j_adapter.get_state(env)? {
            STATE_ON => Ok(CentralState::PoweredOn),
            _ => Ok(CentralState::PoweredOff),
        })
    }
}

jni::bind_java_type! {
    pub BPScanCallback => "com.nonpolynomial.btleplug.android.impl2.BPScanCallback",
    type_map = {
        ScanCallback => android.bluetooth.le.ScanCallback,
        ScanResult => android.bluetooth.le.ScanResult,
    },
    is_instance_of = {
        ScanCallback,
    },
    constructors {
        fn raw_new(handle: jlong),
    },
    native_methods {
        fn n_on_scan_result(handle: jlong, callback_type: jint, result: ScanResult),
        fn n_on_scan_failed(handle: jlong, error_code: jint),
    },
}
impl BPScanCallbackNativeInterface for BPScanCallbackAPI {
    type Error = jni::errors::Error;

    fn n_on_scan_result<'local>(
        env: &mut ::jni::Env<'local>,
        _this: BPScanCallback<'local>,
        handle: jlong,
        callback_type: jint,
        scan_result: ScanResult<'local>,
    ) -> ::std::result::Result<(), Self::Error> {
        let adapter_state = get_rust_data::<AdapterState>(handle).unwrap();
        if callback_type == SCAN_SETTINGS_CALLBACK_TYPE_FIRST_MATCH
            || callback_type == SCAN_SETTINGS_CALLBACK_TYPE_ALL_MATCHES
        {
            let (dev, properties) = get_peripheral_properties(env, &scan_result)?;

            let (p, new) = match adapter_state
                .am
                .peripheral(&PeripheralId(properties.address))
            {
                Some(p) => (p, false),
                None => {
                    let p = Peripheral::new(env, adapter_state.clone(), &dev)?;
                    adapter_state.am.add_peripheral(p.clone());
                    (p, true)
                }
            };

            p.set_properties(properties.clone());

            adapter_state.am.emit(if new {
                CentralEvent::DeviceDiscovered(PeripheralId(properties.address))
            } else {
                CentralEvent::DeviceUpdated(PeripheralId(properties.address))
            });

            adapter_state
                .am
                .emit(CentralEvent::ManufacturerDataAdvertisement {
                    id: PeripheralId(properties.address),
                    manufacturer_data: properties.manufacturer_data,
                });
            adapter_state
                .am
                .emit(CentralEvent::ServiceDataAdvertisement {
                    id: PeripheralId(properties.address),
                    service_data: properties.service_data,
                });
            adapter_state.am.emit(CentralEvent::ServicesAdvertisement {
                id: PeripheralId(properties.address),
                services: properties.services,
            });
        } else if callback_type == SCAN_SETTINGS_CALLBACK_TYPE_MATCH_LOST {
            // todo: clear out entries in adapter manager, but no interface for that
        } else {
            log::warn!("Unrecognized ScannerCallback.onScanResult type: {callback_type:?}")
        }
        Ok(())
    }

    fn n_on_scan_failed<'local>(
        _env: &mut ::jni::Env<'local>,
        _this: BPScanCallback<'local>,
        _handle: jlong,
        error_code: jint,
    ) -> ::std::result::Result<(), Self::Error> {
        // we get this but BTLEPlug doesn't have a way to report this.
        log::error!("Bluetooth scan failed, code: {:?}", error_code);
        Ok(())
    }
}

fn get_peripheral_properties<'local>(
    env: &mut Env<'local>,
    scan_result: &ScanResult<'local>,
) -> std::result::Result<(BluetoothDevice<'local>, PeripheralProperties), jni::errors::Error> {
    let dev = scan_result.get_device(env)?;
    let addr = BDAddr::from_str_delim(&dev.get_address(env)?.try_to_string(env)?).unwrap();
    let scan_record = scan_result.get_scan_record(env)?;

    let j_manufacturer_data = scan_record.get_manufacturer_specific_data(env)?;
    let mut manufacturer_data = HashMap::new();
    if !j_manufacturer_data.is_null() {
        let size = j_manufacturer_data.size(env)?;
        for i in 0..size {
            let k = j_manufacturer_data.key_at(env, i)?;
            let v = j_manufacturer_data.value_at(env, i)?;
            let v = JByteArray::cast_local(env, v)?;
            let v = env.convert_byte_array(v)?;
            manufacturer_data.insert(k.try_into().unwrap(), v);
        }
    }

    let j_service_data = scan_record.get_service_data(env)?;
    let mut service_data = HashMap::new();
    if !j_service_data.is_null() {
        let mut iter = j_service_data.iter(env)?;
        while let Some(entry) = iter.next(env)? {
            let k = entry.key(env)?;
            let k = ParcelUuid::cast_local(env, k)?;
            let k = k.to_string(env)?;
            let k = k.try_to_string(env)?;
            let k = Uuid::try_parse(&k).unwrap();
            let v = entry.value(env)?;
            let v = JByteArray::cast_local(env, v)?;
            let v = env.convert_byte_array(v)?;
            service_data.insert(k, v);
        }
    }

    let j_service_uuids = scan_record.get_service_uuids(env)?;
    let mut services = vec![];
    if !j_service_uuids.is_null() {
        let iter = j_service_uuids.iter(env)?;
        while let Some(entry) = iter.next(env)? {
            let k = ParcelUuid::cast_local(env, entry)?;
            let k = k.to_string(env)?;
            let k = k.try_to_string(env)?;
            let k = Uuid::try_parse(&k).unwrap();
            services.push(k);
        }
    }

    let properties = PeripheralProperties {
        address: addr,
        address_type: None,
        local_name: dev.get_name(env)?.try_to_string(env).ok(),
        tx_power_level: Some(scan_result.get_tx_power(env)? as i16),
        rssi: Some(scan_result.get_rssi(env)? as _),
        manufacturer_data,
        service_data,
        services,
        class: None,
        advertisement_name: None, // TODO
    };

    Ok((dev, properties))
}

pub(super) fn load_java_classes(
    env: &Env,
    ctx: &jni::refs::LoaderContext,
) -> std::result::Result<(), jni::errors::Error> {
    BPScanCallbackAPI::get(env, ctx)?;
    Ok(())
}

impl std::fmt::Debug for Adapter {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Adapter").finish_non_exhaustive()
    }
}
