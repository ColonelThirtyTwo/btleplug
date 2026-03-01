mod connection_state;
mod gatt_callback;
mod operation;

use std::{collections::BTreeSet, pin::Pin, sync::Arc};

use futures::Stream;
use jni::{Env, refs::Global, sys::jint, vm::JavaVM};
use once_cell::sync::OnceCell;
use std::sync::Mutex;
use tokio::sync::oneshot;
use uuid::Uuid;

use crate::{
    api::{
        BDAddr, Characteristic, Descriptor, PeripheralProperties, Service, ValueNotification,
        WriteType,
    },
    common::util::notifications_stream_from_broadcast_receiver,
    droidplug::{
        PeripheralId,
        adapter::AdapterState,
        android_bluetooth::{
            BLUETOOTH_DEVICE_TRANSPORT_LE, BLUETOOTH_GATT_CHARACTERISTIC_WRITE_TYPE_DEFAULT,
            BLUETOOTH_GATT_CHARACTERISTIC_WRITE_TYPE_NO_RESPONSE, BluetoothDevice, BluetoothGatt,
            BluetoothGattCallback, BluetoothGattCharacteristic, BluetoothGattDescriptor,
            check_bluetooth_status_code, check_gatt_code,
        },
        peripheral::{
            connection_state::{ConnectionState, ServiceCache},
            gatt_callback::{BPGattCallback, BPGattCallbackAPI},
            operation::{Operation, OperationError},
        },
    },
};

pub(super) fn load_java_classes(
    env: &Env,
    ctx: &jni::refs::LoaderContext,
) -> std::result::Result<(), jni::errors::Error> {
    BPGattCallbackAPI::get(env, ctx)?;
    Ok(())
}

const CLIENT_CHARACTERISTIC_CONFIGURATION_DESCRIPTOR: Uuid =
    uuid::uuid!("00002902-0000-1000-8000-00805f9b34fb");
const ENABLE_NOTIFICATION_VALUE: [u8; 2] = [0x1, 0x0];
const DISABLE_NOTIFICATION_VALUE: [u8; 2] = [0x2, 0x0];

/// UUID of either a characteristic or descriptor
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
enum BTAccessSource {
    Characteristic {
        service: Uuid,
        characteristic: Uuid,
    },
    Descriptor {
        service: Uuid,
        characteristic: Uuid,
        descriptor: Uuid,
    },
}

/// Android impementation of [`Peripheral`](crate::api::Peripheral)
#[derive(Clone)]
pub struct Peripheral(Arc<PeripheralInner>);

/// Peripheral inner data
struct PeripheralInner {
    /// The peripheral's address
    addr: BDAddr,
    /// The peripheral's Java [`BluetoothDevice`]
    j_device: Global<BluetoothDevice<'static>>,
    /// The adapter this peripheral came from
    adapter: Arc<AdapterState>,
    /// The peripheral properties, updatable
    properties: Mutex<Option<PeripheralProperties>>,

    /// [`BluetoothGatt`] Java object.
    j_gatt: Mutex<Option<Global<BluetoothGatt<'static>>>>,

    /// Data attached to [`BPGattCallback`], contains connection state.
    /// Initialized on connection, or on a call to `notifications`
    conn_state: OnceCell<Arc<ConnectionState>>,
}

impl std::fmt::Debug for Peripheral {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Peripheral")
            .field("addr", &self.0.addr)
            .finish_non_exhaustive()
    }
}

impl Peripheral {
    pub(super) fn new(
        env: &mut Env,
        adapter: Arc<AdapterState>,
        dev: &BluetoothDevice,
    ) -> Result<Self, jni::errors::Error> {
        let dev = env.new_global_ref(dev)?;
        let addr = dev.get_address(env)?.try_to_string(env)?;
        let addr = BDAddr::from_str_delim(&addr).unwrap();
        log::debug!("Create peripheral for {addr}");

        Ok(Self(Arc::new(PeripheralInner {
            addr,
            j_device: dev,
            adapter,
            properties: Mutex::new(None),

            j_gatt: Mutex::new(None),
            conn_state: OnceCell::new(),
        })))
    }

    /// Updates the peripheral properties
    pub(super) fn set_properties(&self, props: PeripheralProperties) {
        *self.0.properties.lock().unwrap() = Some(props);
    }

    /// Gets the Java [`BluetoothDevice`](https://developer.android.com/reference/android/bluetooth/BluetoothDevice).
    ///
    /// Available for advanced functionality, but modifying it outside of the `Peripheral` can
    /// result in unpredictable behavior!
    pub fn java_bluetooth_device(&self) -> &jni::objects::JObject<'static> {
        &self.0.j_device
    }

    async fn connect_inner(&self) -> crate::Result<()> {
        // get or init cb_data with defaults
        let cb_data = self.0.conn_state.get_or_init(Default::default);

        struct ConnectOp(oneshot::Sender<crate::Result<()>>);
        impl Operation for ConnectOp {
            fn into_boxed(self: Box<Self>) -> Box<dyn Operation> {
                self
            }
            fn on_disconnected<'local>(
                self: Box<Self>,
                _env: &mut Env<'local>,
                _j_gatt: BluetoothGatt<'local>,
                status: jint,
            ) -> Result<(), OperationError> {
                let _ = self
                    .0
                    .send(Err(check_gatt_code(status).err().unwrap_or_else(|| {
                        crate::Error::RuntimeError(
                            "onConnectionStateChanged disconnected but no error".into(),
                        )
                    })));
                Ok(())
            }
            fn on_connected<'local>(
                self: Box<Self>,
                _env: &mut Env<'local>,
                _j_gatt: BluetoothGatt<'local>,
                status: jint,
            ) -> Result<(), OperationError> {
                if let Err(e) = check_gatt_code(status) {
                    log::warn!("onConnectionStateChanged connected but with an error: {e:?}");
                }
                let _ = self.0.send(Ok(()));
                Ok(())
            }
        }

        let (send, recv) = oneshot::channel();
        cb_data
            .state
            .schedule_connect(|| {
                let vm = JavaVM::singleton().unwrap();
                vm.attach_current_thread(|env| {
                    let mut j_gatt_lock = self.0.j_gatt.lock().unwrap();
                    if let Some(old) = j_gatt_lock.take() {
                        old.close(env)?;
                    }

                    let callback = BPGattCallback::new(env, cb_data.clone())?;
                    let callback = BluetoothGattCallback::from(callback);

                    log::debug!("Peripheral {}: connecting", self.0.addr);
                    let j_gatt = self.0.j_device.connect_gatt(
                        env,
                        &self.0.adapter.j_context,
                        false,
                        callback,
                        BLUETOOTH_DEVICE_TRANSPORT_LE,
                    )?;

                    *j_gatt_lock = Some(env.new_global_ref(j_gatt)?);
                    crate::Result::Ok(Box::new(ConnectOp(send)) as Box<dyn Operation>)
                })
            })
            .await?;

        // connecting. wait for result
        recv.await
            .map_err(|_| crate::Error::RuntimeError("Sender dropped".into()))?
    }

    fn set_subscribe(&self, characteristic: &Characteristic, enable: bool) -> crate::Result<()> {
        // TODO: resubscribing breaks things, keep track of subscriptions
        let state = self.0.conn_state.get().ok_or(crate::Error::NotConnected)?;
        let j_gatt = self.0.j_gatt.lock().unwrap();
        let j_gatt = j_gatt.as_ref().ok_or(crate::Error::NotConnected)?;

        let key = BTAccessSource::Characteristic {
            service: characteristic.service_uuid,
            characteristic: characteristic.uuid,
        };
        let vm = JavaVM::singleton().unwrap();
        vm.attach_current_thread(|env| {
            let char = state
                .services
                .lock()
                .unwrap()
                .j_characteristics
                .get(&key)
                .map(|v| env.new_local_ref(v))
                .ok_or(crate::Error::NoSuchCharacteristic)??;

            log::trace!(
                "Peripheral {}: set subscription of characteristic {} to {enable}",
                self.0.addr,
                characteristic.uuid
            );
            let v = j_gatt.set_characteristic_notification(env, char, enable)?;
            if !v {
                return Err(crate::Error::RuntimeError(
                    "BluetoothGatt.setCharacteristicNotification returned false".into(),
                ));
            }

            Ok(())
        })
    }

    async fn request_mtu(&self) -> crate::Result<usize> {
        let state = self.0.conn_state.get().ok_or(crate::Error::NotConnected)?;

        struct MtuOp(oneshot::Sender<crate::Result<usize>>);
        impl Operation for MtuOp {
            fn into_boxed(self: Box<Self>) -> Box<dyn Operation> {
                self
            }
            fn on_disconnected<'local>(
                self: Box<Self>,
                _env: &mut Env<'local>,
                _j_gatt: BluetoothGatt<'local>,
                _status: jint,
            ) -> Result<(), OperationError> {
                let _ = self.0.send(Err(crate::Error::NotConnected));
                Ok(())
            }
            fn on_mtu_changed<'local>(
                self: Box<Self>,
                _env: &mut Env<'local>,
                _j_gatt: BluetoothGatt<'local>,
                mtu: jint,
                status: jint,
            ) -> Result<(), OperationError> {
                let _ = self.0.send(check_gatt_code(status).map(|()| mtu as usize));
                Ok(())
            }
        }

        let (send, recv) = oneshot::channel();
        state
            .state
            .schedule(|| {
                let vm = JavaVM::singleton().unwrap();
                let j_gatt = self.0.j_gatt.lock().unwrap();
                let j_gatt = j_gatt.as_ref().ok_or(crate::Error::NotConnected)?;
                vm.attach_current_thread(|env| {
                    if j_gatt.request_mtu(env, 517)? {
                        Ok(())
                    } else {
                        Err(crate::Error::RuntimeError(
                            "BluteoothGATT.requestMtu returned false".into(),
                        ))
                    }
                })?;
                crate::Result::Ok(Box::new(MtuOp(send)))
            })
            .await?;

        recv.await
            .map_err(|_| crate::Error::RuntimeError("Sender dropped".into()))?
    }
}

#[async_trait::async_trait]
impl crate::api::Peripheral for Peripheral {
    fn id(&self) -> PeripheralId {
        PeripheralId(self.0.addr)
    }

    fn address(&self) -> BDAddr {
        self.0.addr
    }

    async fn properties(&self) -> crate::Result<Option<PeripheralProperties>> {
        Ok(self.0.properties.lock().unwrap().clone())
    }

    fn services(&self) -> BTreeSet<Service> {
        self.0
            .conn_state
            .get()
            .map(|cb| cb.services.lock().unwrap().services.clone())
            .unwrap_or_default()
    }

    async fn is_connected(&self) -> crate::Result<bool> {
        Ok(self
            .0
            .conn_state
            .get()
            .map(|state| state.state.is_connected())
            .unwrap_or(false))
    }

    fn mtu(&self) -> u16 {
        self.0
            .conn_state
            .get()
            .map(|conn_state| conn_state.mtu.load(std::sync::atomic::Ordering::Relaxed))
            .unwrap_or(0)
    }

    async fn notifications(
        &self,
    ) -> crate::Result<Pin<Box<dyn Stream<Item = ValueNotification> + Send>>> {
        Ok(notifications_stream_from_broadcast_receiver(
            self.0
                .conn_state
                .get_or_init(Default::default)
                .notifications
                .subscribe(),
        ))
    }

    async fn connect(&self) -> crate::Result<()> {
        // Android has a long-standing bug where no services will be discovered, so work around that here...
        for _ in 0..3 {
            self.connect_inner().await?;
            self.request_mtu().await?;
            self.discover_services().await?;
            if !self
                .0
                .conn_state
                .get()
                .unwrap()
                .services
                .lock()
                .unwrap()
                .services
                .is_empty()
            {
                return Ok(());
            }
            self.disconnect().await?;
            tokio::time::sleep(tokio::time::Duration::from_millis(250)).await;
        }

        Err(crate::Error::RuntimeError("Too many reconnects".into()))
    }

    async fn disconnect(&self) -> crate::Result<()> {
        let state = self.0.conn_state.get().ok_or(crate::Error::NotConnected)?;

        struct DisconnectOp(oneshot::Sender<crate::Result<()>>);
        impl Operation for DisconnectOp {
            fn into_boxed(self: Box<Self>) -> Box<dyn Operation> {
                self
            }
            fn on_disconnected<'local>(
                self: Box<Self>,
                _env: &mut Env<'local>,
                _j_gatt: BluetoothGatt<'local>,
                status: jint,
            ) -> Result<(), OperationError> {
                if let Err(e) = check_gatt_code(status) {
                    log::warn!(
                        "onConnectionStateChanged disconnected as requested but with an error: {e:?}"
                    );
                }
                let _ = self.0.send(Ok(()));
                Ok(())
            }
            fn on_connected<'local>(
                self: Box<Self>,
                _env: &mut Env<'local>,
                _j_gatt: BluetoothGatt<'local>,
                status: jint,
            ) -> Result<(), OperationError> {
                let _ = self
                    .0
                    .send(Err(check_gatt_code(status).err().unwrap_or_else(|| {
                        crate::Error::RuntimeError(
                            "onConnectionStateChanged disconnected but no error".into(),
                        )
                    })));
                Ok(())
            }
        }

        let (send, recv) = oneshot::channel();
        state
            .state
            .schedule(|| {
                let vm = JavaVM::singleton().unwrap();
                let j_gatt = self.0.j_gatt.lock().unwrap();
                let j_gatt = j_gatt.as_ref().ok_or(crate::Error::NotConnected)?;
                vm.attach_current_thread(|env| j_gatt.disconnect(env))?;
                crate::Result::Ok(Box::new(DisconnectOp(send)))
            })
            .await?;

        recv.await
            .map_err(|_| crate::Error::RuntimeError("Sender dropped".into()))??;

        let mut j_gatt = self.0.j_gatt.lock().unwrap();
        if let Some(j_gatt) = j_gatt.take() {
            JavaVM::singleton()
                .unwrap()
                .attach_current_thread(|env| j_gatt.close(env))?;
        }
        Ok(())
    }

    async fn discover_services(&self) -> crate::Result<()> {
        let state = self.0.conn_state.get().ok_or(crate::Error::NotConnected)?;

        struct DiscoverServicesOp(oneshot::Sender<crate::Result<()>>);
        impl Operation for DiscoverServicesOp {
            fn into_boxed(self: Box<Self>) -> Box<dyn Operation> {
                self
            }
            fn on_disconnected<'local>(
                self: Box<Self>,
                _env: &mut Env<'local>,
                _j_gatt: BluetoothGatt<'local>,
                _status: jint,
            ) -> Result<(), OperationError> {
                let _ = self.0.send(Err(crate::Error::NotConnected));
                Ok(())
            }
            fn on_services_discovered<'local>(
                self: Box<Self>,
                _env: &mut Env<'local>,
                _j_gatt: BluetoothGatt<'local>,
                status: jint,
                _services: &ServiceCache,
            ) -> Result<(), OperationError> {
                let _ = self.0.send(check_gatt_code(status));
                Ok(())
            }
        }

        let (send, recv) = oneshot::channel();
        state
            .state
            .schedule(|| {
                let vm = JavaVM::singleton().unwrap();
                let j_gatt = self.0.j_gatt.lock().unwrap();
                let j_gatt = j_gatt.as_ref().ok_or(crate::Error::NotConnected)?;
                vm.attach_current_thread(|env| {
                    log::trace!("Peripheral {}: discover services", self.0.addr);
                    if j_gatt.discover_services(env)? {
                        Ok(())
                    } else {
                        Err(crate::Error::RuntimeError(
                            "BluetoothGATT.discoverServices returned false".into(),
                        ))
                    }
                })?;
                crate::Result::Ok(Box::new(DiscoverServicesOp(send)))
            })
            .await?;

        recv.await
            .map_err(|_| crate::Error::RuntimeError("Sender dropped".into()))?
    }

    async fn subscribe(&self, characteristic: &Characteristic) -> crate::Result<()> {
        let descriptor = Descriptor {
            uuid: CLIENT_CHARACTERISTIC_CONFIGURATION_DESCRIPTOR,
            service_uuid: characteristic.service_uuid,
            characteristic_uuid: characteristic.uuid,
        };

        self.set_subscribe(characteristic, true)?;
        self.write_descriptor(&descriptor, &ENABLE_NOTIFICATION_VALUE)
            .await
            .inspect_err(|_| {
                let _ = self.set_subscribe(characteristic, false);
            })
    }

    async fn unsubscribe(&self, characteristic: &Characteristic) -> crate::Result<()> {
        let descriptor = Descriptor {
            uuid: CLIENT_CHARACTERISTIC_CONFIGURATION_DESCRIPTOR,
            service_uuid: characteristic.service_uuid,
            characteristic_uuid: characteristic.uuid,
        };

        self.write_descriptor(&descriptor, &DISABLE_NOTIFICATION_VALUE)
            .await?;
        self.set_subscribe(characteristic, false)
    }

    async fn write(
        &self,
        characteristic: &Characteristic,
        data: &[u8],
        write_type: WriteType,
    ) -> crate::Result<()> {
        let state = self.0.conn_state.get().ok_or(crate::Error::NotConnected)?;
        let key = BTAccessSource::Characteristic {
            service: characteristic.service_uuid,
            characteristic: characteristic.uuid,
        };

        struct CharWriteOp {
            key: BTAccessSource,
            send: oneshot::Sender<crate::Result<()>>,
        }
        impl Operation for CharWriteOp {
            fn into_boxed(self: Box<Self>) -> Box<dyn Operation> {
                self
            }
            fn on_disconnected<'local>(
                self: Box<Self>,
                _env: &mut Env<'local>,
                _j_gatt: BluetoothGatt<'local>,
                _status: jint,
            ) -> Result<(), OperationError> {
                let _ = self.send.send(Err(crate::Error::NotConnected));
                Ok(())
            }
            fn on_characteristic_write<'local>(
                self: Box<Self>,
                _env: &mut Env<'local>,
                _j_gatt: BluetoothGatt<'local>,
                _j_characteristic: BluetoothGattCharacteristic<'local>,
                key: BTAccessSource,
                res: Result<(), crate::Error>,
            ) -> Result<(), OperationError> {
                if key != self.key {
                    log::warn!(
                        "Operation got onCharacteristicWrite for wrong characteristic - expected {:?}, got {:?}",
                        self.key,
                        key
                    );
                    return Err(OperationError::ReplaceOperation(self));
                }
                let _ = self.send.send(res);
                Ok(())
            }
        }

        let (send, recv) = oneshot::channel();
        state
            .state
            .schedule(|| {
                let vm = JavaVM::singleton().unwrap();
                let j_gatt = self.0.j_gatt.lock().unwrap();
                let j_gatt = j_gatt.as_ref().ok_or(crate::Error::NotConnected)?;
                vm.attach_current_thread(|env| {
                    let characteristic = state
                        .services
                        .lock()
                        .unwrap()
                        .j_characteristics
                        .get(&key)
                        .map(|ch| env.new_local_ref(ch))
                        .ok_or(crate::Error::NoSuchCharacteristic)??;
                    let value = env.byte_array_from_slice(data)?;
                    log::trace!("Peripheral {}: write to {key:?}", self.0.addr);
                    let write_type = match write_type {
                        WriteType::WithResponse => BLUETOOTH_GATT_CHARACTERISTIC_WRITE_TYPE_DEFAULT,
                        WriteType::WithoutResponse => {
                            BLUETOOTH_GATT_CHARACTERISTIC_WRITE_TYPE_NO_RESPONSE
                        }
                    };
                    check_bluetooth_status_code(j_gatt.write_characteristic(
                        env,
                        characteristic,
                        value,
                        write_type,
                    )?)
                })?;
                Ok(Box::new(CharWriteOp { key, send }))
            })
            .await?;

        recv.await
            .map_err(|_| crate::Error::RuntimeError("Sender dropped".into()))?
    }

    async fn read(&self, characteristic: &Characteristic) -> crate::Result<Vec<u8>> {
        let state = self.0.conn_state.get().ok_or(crate::Error::NotConnected)?;
        let key = BTAccessSource::Characteristic {
            service: characteristic.service_uuid,
            characteristic: characteristic.uuid,
        };

        struct CharReadOp {
            key: BTAccessSource,
            send: oneshot::Sender<crate::Result<Vec<u8>>>,
        }
        impl Operation for CharReadOp {
            fn into_boxed(self: Box<Self>) -> Box<dyn Operation> {
                self
            }
            fn on_disconnected<'local>(
                self: Box<Self>,
                _env: &mut Env<'local>,
                _j_gatt: BluetoothGatt<'local>,
                _status: jint,
            ) -> Result<(), OperationError> {
                let _ = self.send.send(Err(crate::Error::NotConnected));
                Ok(())
            }
            fn on_characteristic_read<'local>(
                self: Box<Self>,
                _env: &mut Env<'local>,
                _j_gatt: BluetoothGatt<'local>,
                _j_characteristic: BluetoothGattCharacteristic<'local>,
                key: BTAccessSource,
                res: Result<Vec<u8>, crate::Error>,
            ) -> Result<(), OperationError> {
                if key != self.key {
                    log::warn!(
                        "Operation got onCharacteristicRead for wrong characteristic - expected {:?}, got {:?}",
                        self.key,
                        key
                    );
                    return Err(OperationError::ReplaceOperation(self));
                }
                let _ = self.send.send(res);
                Ok(())
            }
        }

        let (send, recv) = oneshot::channel();
        state
            .state
            .schedule(|| {
                let vm = JavaVM::singleton().unwrap();
                let j_gatt = self.0.j_gatt.lock().unwrap();
                let j_gatt = j_gatt.as_ref().ok_or(crate::Error::NotConnected)?;
                vm.attach_current_thread(|env| {
                    let characteristic = state
                        .services
                        .lock()
                        .unwrap()
                        .j_characteristics
                        .get(&key)
                        .map(|ch| env.new_local_ref(ch))
                        .ok_or(crate::Error::NoSuchCharacteristic)??;
                    log::trace!("Peripheral {}: read from {key:?}", self.0.addr);
                    if j_gatt.read_characteristic(env, characteristic)? {
                        Ok(())
                    } else {
                        Err(crate::Error::RuntimeError(
                            "BluetoothGATT.readCharacteristic returned false".into(),
                        ))
                    }
                })?;
                Ok(Box::new(CharReadOp { key, send }))
            })
            .await?;

        recv.await
            .map_err(|_| crate::Error::RuntimeError("Sender dropped".into()))?
    }

    async fn write_descriptor(&self, descriptor: &Descriptor, data: &[u8]) -> crate::Result<()> {
        let state = self.0.conn_state.get().ok_or(crate::Error::NotConnected)?;
        let key = BTAccessSource::Descriptor {
            service: descriptor.service_uuid,
            characteristic: descriptor.characteristic_uuid,
            descriptor: descriptor.uuid,
        };

        struct DescWriteOp {
            key: BTAccessSource,
            send: oneshot::Sender<crate::Result<()>>,
        }
        impl Operation for DescWriteOp {
            fn into_boxed(self: Box<Self>) -> Box<dyn Operation> {
                self
            }
            fn on_disconnected<'local>(
                self: Box<Self>,
                _env: &mut Env<'local>,
                _j_gatt: BluetoothGatt<'local>,
                _status: jint,
            ) -> Result<(), OperationError> {
                let _ = self.send.send(Err(crate::Error::NotConnected));
                Ok(())
            }
            fn on_descriptor_write<'local>(
                self: Box<Self>,
                _env: &mut Env<'local>,
                _j_gatt: BluetoothGatt<'local>,
                _j_description: BluetoothGattDescriptor<'local>,
                key: BTAccessSource,
                res: Result<(), crate::Error>,
            ) -> Result<(), OperationError> {
                if key != self.key {
                    log::warn!(
                        "Operation got onDescriptorWrite for wrong descriptor - expected {:?}, got {:?}",
                        self.key,
                        key
                    );
                    return Err(OperationError::ReplaceOperation(self));
                }
                let _ = self.send.send(res);
                Ok(())
            }
        }

        let (send, recv) = oneshot::channel();
        state
            .state
            .schedule(|| {
                let vm = JavaVM::singleton().unwrap();
                let j_gatt = self.0.j_gatt.lock().unwrap();
                let j_gatt = j_gatt.as_ref().ok_or(crate::Error::NotConnected)?;
                vm.attach_current_thread(|env| {
                    let j_descriptor = state
                        .services
                        .lock()
                        .unwrap()
                        .j_descriptors
                        .get(&key)
                        .map(|ch| env.new_local_ref(ch))
                        .ok_or(crate::Error::NoSuchCharacteristic)??;
                    let value = env.byte_array_from_slice(data)?;
                    log::trace!("Peripheral {}: write to {key:?}", self.0.addr);
                    check_bluetooth_status_code(j_gatt.write_descriptor(
                        env,
                        j_descriptor,
                        value,
                    )?)
                })?;
                Ok(Box::new(DescWriteOp { key, send }))
            })
            .await?;

        recv.await
            .map_err(|_| crate::Error::RuntimeError("Sender dropped".into()))?
    }

    async fn read_descriptor(&self, descriptor: &Descriptor) -> crate::Result<Vec<u8>> {
        let state = self.0.conn_state.get().ok_or(crate::Error::NotConnected)?;
        let key = BTAccessSource::Descriptor {
            service: descriptor.service_uuid,
            characteristic: descriptor.characteristic_uuid,
            descriptor: descriptor.uuid,
        };

        struct DescReadOp {
            key: BTAccessSource,
            send: oneshot::Sender<crate::Result<Vec<u8>>>,
        }
        impl Operation for DescReadOp {
            fn into_boxed(self: Box<Self>) -> Box<dyn Operation> {
                self
            }
            fn on_disconnected<'local>(
                self: Box<Self>,
                _env: &mut Env<'local>,
                _j_gatt: BluetoothGatt<'local>,
                _status: jint,
            ) -> Result<(), OperationError> {
                let _ = self.send.send(Err(crate::Error::NotConnected));
                Ok(())
            }
            fn on_descriptor_read<'local>(
                self: Box<Self>,
                _env: &mut Env<'local>,
                _j_gatt: BluetoothGatt<'local>,
                _j_descriptor: BluetoothGattDescriptor<'local>,
                key: BTAccessSource,
                res: Result<Vec<u8>, crate::Error>,
            ) -> Result<(), OperationError> {
                if key != self.key {
                    log::warn!(
                        "Operation got onDescriptorRead for wrong descriptor - expected {:?}, got {:?}",
                        self.key,
                        key
                    );
                    return Err(OperationError::ReplaceOperation(self));
                }
                let _ = self.send.send(res);
                Ok(())
            }
        }

        let (send, recv) = oneshot::channel();
        state
            .state
            .schedule(|| {
                let vm = JavaVM::singleton().unwrap();
                let j_gatt = self.0.j_gatt.lock().unwrap();
                let j_gatt = j_gatt.as_ref().ok_or(crate::Error::NotConnected)?;
                vm.attach_current_thread(|env| {
                    let j_descriptor = state
                        .services
                        .lock()
                        .unwrap()
                        .j_descriptors
                        .get(&key)
                        .map(|ch| env.new_local_ref(ch))
                        .ok_or(crate::Error::NoSuchCharacteristic)??;
                    log::trace!("Peripheral {}: read from {key:?}", self.0.addr);
                    if j_gatt.read_descriptor(env, j_descriptor)? {
                        Ok(())
                    } else {
                        Err(crate::Error::RuntimeError(
                            "BluetoothGATT.readDescriptor returned false".into(),
                        ))
                    }
                })?;
                Ok(Box::new(DescReadOp { key, send }))
            })
            .await?;

        recv.await
            .map_err(|_| crate::Error::RuntimeError("Sender dropped".into()))?
    }
}

impl std::ops::Drop for PeripheralInner {
    // once the last `Peripheral` handle is dropped, we can drop close the Gatt client.
    // TODO: this never happens since the adapter keeps the peripheral around forever...
    fn drop(&mut self) {
        let vm = JavaVM::singleton().unwrap();
        let err = vm.attach_current_thread(|env| {
            if let Some(j_gatt) = self.j_gatt.get_mut().unwrap().take() {
                log::debug!("Closing gatt client for peripheral {}", self.addr);
                j_gatt.close(env)?;
            }
            Result::<_, jni::errors::Error>::Ok(())
        });
        if let Err(e) = err {
            log::error!("Error closing GATT: {e:?}");
        }
    }
}
