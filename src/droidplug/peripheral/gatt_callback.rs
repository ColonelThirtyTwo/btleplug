use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

use jni::{
    Env, bind_java_type,
    objects::JByteArray,
    sys::{jint, jlong},
};

use crate::{
    api::{CharPropFlags, Characteristic, Descriptor, Service, ValueNotification},
    droidplug::{
        android_bluetooth::{
            BLUETOOTH_PROFILE_STATE_CONNECTED, BLUETOOTH_PROFILE_STATE_DISCONNECTED, BluetoothGatt,
            BluetoothGattCallback, BluetoothGattCharacteristic, BluetoothGattDescriptor,
            BluetoothGattService, GATT_SUCCESS, for_each_with_frame,
        },
        attached_rust_data::{attach_rust_data, get_rust_data},
        peripheral::{
            BTAccessSource, connection_state::ConnectionState, connection_state::ServiceCache,
        },
    },
};

bind_java_type! {
    /// Our [`BluetoothGattCallback`] subclass.
    ///
    /// Will update a [`ConnectionState`] attached with [`attach_rust_data`] via the
    /// callbacks.
    pub BPGattCallback => "com.nonpolynomial.btleplug.android.impl2.BPGattCallback",
    type_map {
        BluetoothGatt => android.bluetooth.BluetoothGatt,
        BluetoothGattCallback => android.bluetooth.BluetoothGattCallback,
        BluetoothGattCharacteristic => android.bluetooth.BluetoothGattCharacteristic,
        BluetoothGattDescriptor => android.bluetooth.BluetoothGattDescriptor,
    },
    is_instance_of {
        base: BluetoothGattCallback,
    },
    constructors {
        fn raw_new(handle: jlong),
    },
    native_methods {
        fn n_on_connection_state_changed(handle: jlong, gatt: BluetoothGatt, status: jint, new_state: jint),
        fn n_on_services_discovered(handle: jlong, gatt: BluetoothGatt, status: jint),
        fn n_on_services_changed(handle: jlong),
        fn n_on_mtu_changed(handle: jlong, gatt: BluetoothGatt, mtu: jint, status: jint),
        fn n_on_characteristic_changed(handle: jlong, gatt: BluetoothGatt, characteristic: BluetoothGattCharacteristic, value: jbyte[]),
        fn n_on_characteristic_read(handle: jlong, gatt: BluetoothGatt, characteristic: BluetoothGattCharacteristic, value: jbyte[], status: jint),
        fn n_on_characteristic_write(handle: jlong, gatt: BluetoothGatt, characteristic: BluetoothGattCharacteristic, status: jint),
        fn n_on_descriptor_read(handle: jlong, gatt: BluetoothGatt, descriptor: BluetoothGattDescriptor, value: jbyte[], status: jint),
        fn n_on_descriptor_write(handle: jlong, gatt: BluetoothGatt, descriptor: BluetoothGattDescriptor, status: jint),
    },
}

impl<'local> BPGattCallback<'local> {
    pub(super) fn new(
        env: &mut Env<'local>,
        cb_data: Arc<ConnectionState>,
    ) -> Result<Self, jni::errors::Error> {
        attach_rust_data(env, cb_data, |env, handle| {
            BPGattCallback::raw_new(env, handle)
        })
    }
}

impl BPGattCallbackNativeInterface for BPGattCallbackAPI {
    type Error = jni::errors::Error;

    fn n_on_services_discovered<'local>(
        env: &mut Env<'local>,
        _this: BPGattCallback<'local>,
        handle: jlong,
        j_gatt: BluetoothGatt<'local>,
        status: jint,
    ) -> Result<(), Self::Error> {
        let Some(state) = get_rust_data::<ConnectionState>(handle) else {
            log::warn!("n_on_services_discovered with handle {handle} but no attached data");
            return Ok(());
        };
        log::trace!("Services discovered: {status:?}");

        let mut services_lock = state.services.lock().unwrap();

        if status == GATT_SUCCESS {
            // discovery ok, populate `BPGattCallbackData.service_cache`
            let j_services = j_gatt.get_services(env)?;
            let mut services = BTreeSet::new();
            let mut j_chars = BTreeMap::new();
            let mut j_descs = BTreeMap::new();

            let serv_it = j_services.iter(env)?;
            for_each_with_frame(env, 0x20, serv_it, |env, j_service| {
                let j_service = env.as_cast::<BluetoothGattService>(j_service)?;
                let mut service_chars = BTreeSet::new();
                let serv_uuid = j_service.get_uuid(env)?;
                let serv_uuid = serv_uuid.as_rust(env)?;

                let serv_type = j_service.get_type(env)?;

                let j_char_list = j_service.get_characteristics(env)?;
                let j_char_it = j_char_list.iter(env)?;
                for_each_with_frame(env, 0x20, j_char_it, |env, j_char| {
                    let j_char = env.as_cast::<BluetoothGattCharacteristic>(j_char)?;
                    let char_uuid = j_char.get_uuid(env)?;
                    let char_uuid = char_uuid.as_rust(env)?;

                    let j_properties = j_char.get_properties(env)?;
                    let mut properties = CharPropFlags::empty();
                    // bits from BluetoothGattCharacteristic.PROPERTY_*
                    if (j_properties & 0x1) != 0 {
                        properties = properties.union(CharPropFlags::BROADCAST);
                    }
                    if (j_properties & 0x2) != 0 {
                        properties = properties.union(CharPropFlags::READ);
                    }
                    if (j_properties & 0x4) != 0 {
                        properties = properties.union(CharPropFlags::WRITE_WITHOUT_RESPONSE);
                    }
                    if (j_properties & 0x8) != 0 {
                        properties = properties.union(CharPropFlags::WRITE);
                    }
                    if (j_properties & 0x10) != 0 {
                        properties = properties.union(CharPropFlags::NOTIFY);
                    }

                    let mut char_descriptors = BTreeSet::new();
                    let j_desc_list = j_char.get_descriptors(env)?;
                    let j_desc_it = j_desc_list.iter(env)?;
                    for_each_with_frame(env, 0x20, j_desc_it, |env, j_desc| {
                        let j_desc = env.as_cast::<BluetoothGattDescriptor>(j_desc)?;
                        let desc_uuid = j_desc.get_uuid(env)?;
                        let desc_uuid = desc_uuid.as_rust(env)?;

                        char_descriptors.insert(Descriptor {
                            uuid: desc_uuid,
                            service_uuid: serv_uuid,
                            characteristic_uuid: char_uuid,
                        });
                        let key = BTAccessSource::Descriptor {
                            service: serv_uuid,
                            characteristic: char_uuid,
                            descriptor: desc_uuid,
                        };
                        j_descs.insert(key, env.new_global_ref(&*j_desc)?);
                        Result::<_, jni::errors::Error>::Ok(())
                    })?;

                    service_chars.insert(Characteristic {
                        uuid: char_uuid,
                        service_uuid: serv_uuid,
                        properties,
                        descriptors: char_descriptors,
                    });
                    let key = BTAccessSource::Characteristic {
                        service: serv_uuid,
                        characteristic: char_uuid,
                    };
                    j_chars.insert(key, env.new_global_ref(&*j_char)?);
                    Result::<_, jni::errors::Error>::Ok(())
                })?;

                services.insert(Service {
                    uuid: serv_uuid,
                    // BluetoothGattSerivce.SERVICE_TYPE_PRIMARY
                    primary: serv_type == 0,
                    characteristics: service_chars,
                });
                Result::<_, jni::errors::Error>::Ok(())
            })?;

            *services_lock = ServiceCache {
                services,
                j_characteristics: j_chars,
                j_descriptors: j_descs,
            };
        } else {
            *services_lock = Default::default();
        }

        state
            .state
            .on_services_discovered(env, j_gatt, status, &services_lock)
    }

    fn n_on_services_changed<'local>(
        _env: &mut Env<'local>,
        _this: BPGattCallback<'local>,
        handle: ::jni::sys::jlong,
    ) -> Result<(), Self::Error> {
        let Some(state) = get_rust_data::<ConnectionState>(handle) else {
            log::warn!("n_on_services_changed with handle {handle} but no attached data");
            return Ok(());
        };
        log::warn!("Services changed");

        *state.services.lock().unwrap() = Default::default();
        // TODO: should notify the client, but don't have any api to do that
        Ok(())
    }

    fn n_on_mtu_changed<'local>(
        env: &mut Env<'local>,
        _this: BPGattCallback<'local>,
        handle: jlong,
        j_gatt: BluetoothGatt<'local>,
        mtu: jint,
        status: jint,
    ) -> Result<(), Self::Error> {
        let Some(state) = get_rust_data::<ConnectionState>(handle) else {
            log::warn!("n_on_mtu_changed with handle {handle} but no attached data");
            return Ok(());
        };

        log::trace!("Connection MTU: {mtu:?} {status:?}");

        state
            .mtu
            .store(mtu as u16, std::sync::atomic::Ordering::Relaxed);
        state.state.on_mtu_changed(env, j_gatt, mtu, status)?;
        Ok(())
    }

    fn n_on_connection_state_changed<'local>(
        env: &mut Env<'local>,
        _this: BPGattCallback<'local>,
        handle: jlong,
        j_gatt: BluetoothGatt<'local>,
        status: jint,
        new_state: jint,
    ) -> Result<(), Self::Error> {
        let Some(state) = get_rust_data::<ConnectionState>(handle) else {
            log::warn!("n_on_connection_state_changed with handle {handle} but no attached data");
            return Ok(());
        };

        log::trace!("Connection state changed: {status:?} {new_state:?}");

        if new_state == BLUETOOTH_PROFILE_STATE_CONNECTED {
            state.state.on_connected(env, j_gatt, status)?;
        } else if new_state == BLUETOOTH_PROFILE_STATE_DISCONNECTED {
            // clear cached services since they may change
            *state.services.lock().unwrap() = Default::default();

            state.state.on_disconnected(env, j_gatt, status)?;
        } else {
            log::warn!("onConnectionStateChange: unrecognized state: {new_state:?}");
        }
        Ok(())
    }

    fn n_on_characteristic_changed<'local>(
        env: &mut Env<'local>,
        _this: BPGattCallback<'local>,
        handle: jlong,
        _j_gatt: BluetoothGatt<'local>,
        characteristic: BluetoothGattCharacteristic<'local>,
        value: JByteArray<'local>,
    ) -> Result<(), Self::Error> {
        let Some(state) = get_rust_data::<ConnectionState>(handle) else {
            log::warn!("n_on_characteristic_changed with handle {handle} but no matching data");
            return Ok(());
        };

        let service_uuid = characteristic
            .get_service(env)?
            .get_uuid(env)?
            .as_rust(env)?;
        let uuid = characteristic.get_uuid(env)?.as_rust(env)?;
        log::trace!("Characteristic changed: {uuid}");

        let value = JByteArray::cast_local(env, value)?;
        let value = env.convert_byte_array(value)?;

        let _ = state.notifications.send(ValueNotification {
            service_uuid,
            uuid,
            value,
        });
        Ok(())
    }

    fn n_on_characteristic_read<'local>(
        env: &mut Env<'local>,
        _this: BPGattCallback<'local>,
        handle: jlong,
        j_gatt: BluetoothGatt<'local>,
        j_characteristic: BluetoothGattCharacteristic<'local>,
        value: JByteArray<'local>,
        status: jint,
    ) -> Result<(), Self::Error> {
        let Some(state) = get_rust_data::<ConnectionState>(handle) else {
            log::warn!("n_on_characteristic_read with handle {handle} but no matching data");
            return Ok(());
        };

        state
            .state
            .on_characteristic_read(env, j_gatt, j_characteristic, value, status)?;
        Ok(())
    }

    fn n_on_characteristic_write<'local>(
        env: &mut Env<'local>,
        _this: BPGattCallback<'local>,
        handle: jlong,
        j_gatt: BluetoothGatt<'local>,
        j_characteristic: BluetoothGattCharacteristic<'local>,
        status: jint,
    ) -> Result<(), Self::Error> {
        let Some(state) = get_rust_data::<ConnectionState>(handle) else {
            log::warn!("n_on_characteristic_write with handle {handle} but no matching data");
            return Ok(());
        };

        state
            .state
            .on_characteristic_write(env, j_gatt, j_characteristic, status)?;
        Ok(())
    }

    fn n_on_descriptor_read<'local>(
        env: &mut Env<'local>,
        _this: BPGattCallback<'local>,
        handle: jlong,
        j_gatt: BluetoothGatt<'local>,
        j_descriptor: BluetoothGattDescriptor<'local>,
        value: JByteArray<'local>,
        status: jint,
    ) -> Result<(), Self::Error> {
        let Some(state) = get_rust_data::<ConnectionState>(handle) else {
            log::warn!("n_on_descriptor_read with handle {handle} but no matching data");
            return Ok(());
        };

        state
            .state
            .on_descriptor_read(env, j_gatt, j_descriptor, value, status)?;
        Ok(())
    }

    fn n_on_descriptor_write<'local>(
        env: &mut Env<'local>,
        _this: BPGattCallback<'local>,
        handle: jlong,
        j_gatt: BluetoothGatt<'local>,
        j_descriptor: BluetoothGattDescriptor<'local>,
        status: jint,
    ) -> Result<(), Self::Error> {
        let Some(state) = get_rust_data::<ConnectionState>(handle) else {
            log::warn!("n_on_descriptor_write with handle {handle} but no matching data");
            return Ok(());
        };

        state
            .state
            .on_descriptor_write(env, j_gatt, j_descriptor, status)?;
        Ok(())
    }
}
