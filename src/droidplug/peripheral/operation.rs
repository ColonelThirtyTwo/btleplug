use jni::{Env, objects::JByteArray, sys::jint};
use std::sync::Mutex;

use crate::droidplug::{
    android_bluetooth::{
        BluetoothGatt, BluetoothGattCharacteristic, BluetoothGattDescriptor, check_gatt_code,
    },
    peripheral::{BTAccessSource, connection_state::ServiceCache},
};

/// State machine for the Android GATT client.
///
/// The Android GATT client only really supports one operation at a time - i.e. if you write to a characteristic, you
/// need to wait for the operation to finish before doing another read or write. To handle this, Peripheral methods
/// register a structure implementing `Operation` before starting the operation, which receives the GATT callbacks
/// during the operation - for example, by sending a `oneshot` when the operation completes.
pub trait Operation: Send + 'static {
    /// Returns `self` as a trait object.
    fn into_boxed(self: Box<Self>) -> Box<dyn Operation>;

    /// Called if the device disconnects during the operation.
    fn on_disconnected<'local>(
        self: Box<Self>,
        env: &mut Env<'local>,
        j_gatt: BluetoothGatt<'local>,
        status: jint,
    ) -> Result<(), OperationError>;

    fn on_connected<'local>(
        self: Box<Self>,
        env: &mut Env<'local>,
        j_gatt: BluetoothGatt<'local>,
        status: jint,
    ) -> Result<(), OperationError> {
        let _ = env;
        let _ = j_gatt;
        let _ = status;
        log::warn!("Operation was not expecting a GATT onConnected call");
        Err(OperationError::ReplaceOperation(self.into_boxed()))
    }

    fn on_services_discovered<'local>(
        self: Box<Self>,
        env: &mut Env<'local>,
        j_gatt: BluetoothGatt<'local>,
        status: jint,
        services: &ServiceCache,
    ) -> Result<(), OperationError> {
        let _ = env;
        let _ = j_gatt;
        let _ = status;
        let _ = services;
        log::warn!("Operation was not expecting a GATT onServicesDiscovered call");
        Err(OperationError::ReplaceOperation(self.into_boxed()))
    }

    fn on_mtu_changed<'local>(
        self: Box<Self>,
        env: &mut Env<'local>,
        j_gatt: BluetoothGatt<'local>,
        mtu: jint,
        status: jint,
    ) -> Result<(), OperationError> {
        let _ = env;
        let _ = j_gatt;
        let _ = mtu;
        let _ = status;
        // Not warning here since it may happen at any time
        Err(OperationError::ReplaceOperation(self.into_boxed()))
    }

    fn on_characteristic_read<'local>(
        self: Box<Self>,
        env: &mut Env<'local>,
        j_gatt: BluetoothGatt<'local>,
        j_characteristic: BluetoothGattCharacteristic<'local>,
        key: BTAccessSource,
        res: Result<Vec<u8>, crate::Error>,
    ) -> Result<(), OperationError> {
        let _ = env;
        let _ = j_gatt;
        let _ = j_characteristic;
        let _ = key;
        let _ = res;
        log::warn!("Operation was not expecting a GATT onCharacteristicRead call");
        Err(OperationError::ReplaceOperation(self.into_boxed()))
    }

    fn on_characteristic_write<'local>(
        self: Box<Self>,
        env: &mut Env<'local>,
        j_gatt: BluetoothGatt<'local>,
        j_characteristic: BluetoothGattCharacteristic<'local>,
        key: BTAccessSource,
        res: Result<(), crate::Error>,
    ) -> Result<(), OperationError> {
        let _ = env;
        let _ = j_gatt;
        let _ = j_characteristic;
        let _ = key;
        let _ = res;
        log::warn!("Operation was not expecting a GATT onCharacteristicWrite call");
        Err(OperationError::ReplaceOperation(self.into_boxed()))
    }

    fn on_descriptor_read<'local>(
        self: Box<Self>,
        env: &mut Env<'local>,
        j_gatt: BluetoothGatt<'local>,
        j_characteristic: BluetoothGattDescriptor<'local>,
        key: BTAccessSource,
        res: Result<Vec<u8>, crate::Error>,
    ) -> Result<(), OperationError> {
        let _ = env;
        let _ = j_gatt;
        let _ = j_characteristic;
        let _ = key;
        let _ = res;
        log::warn!("Operation was not expecting a GATT onDescriptorRead call");
        Err(OperationError::ReplaceOperation(self.into_boxed()))
    }

    fn on_descriptor_write<'local>(
        self: Box<Self>,
        env: &mut Env<'local>,
        j_gatt: BluetoothGatt<'local>,
        j_characteristic: BluetoothGattDescriptor<'local>,
        key: BTAccessSource,
        res: Result<(), crate::Error>,
    ) -> Result<(), OperationError> {
        let _ = env;
        let _ = j_gatt;
        let _ = j_characteristic;
        let _ = key;
        let _ = res;
        log::warn!("Operation was not expecting a GATT onDescriptorWrite call");
        Err(OperationError::ReplaceOperation(self.into_boxed()))
    }
}

/// Error from the [`Operation`] methods
pub enum OperationError {
    /// Java error
    Jni(jni::errors::Error),
    /// The GATT callback was unexpected (ex. a write callback for a read operation).
    /// Should return the current operation, so that the state machine can replace it.
    ReplaceOperation(Box<dyn Operation>),
}
impl From<jni::errors::Error> for OperationError {
    fn from(value: jni::errors::Error) -> Self {
        Self::Jni(value)
    }
}

/// GATT client state
#[derive(Default)]
enum State {
    #[default]
    Disconnected,
    Idle,
    Running {
        op: Box<dyn Operation>,
        connected: bool,
    },
}

/// Holder and notifier for the current GATT state and operation.
///
/// Manages [`Operation`]s and forwards `BTGattCallback` calls to the operation.
#[derive(Default)]
pub struct StateSlot {
    state: Mutex<State>,
    change_notify: tokio::sync::Notify,
}
impl StateSlot {
    /// Tests if the GATT client is currently connected.
    pub fn is_connected(&self) -> bool {
        match *self.state.lock().unwrap() {
            State::Disconnected => false,
            State::Idle => true,
            State::Running { connected, .. } => connected,
        }
    }

    /// Wait for the current operation to finish, then create and execute an operation.
    ///
    /// `exec` should start the operation, then return a boxed [`OperationTrait`] that will be
    /// stored and have its methods called when the operation is complete.
    ///
    /// If the device disconnects while waiting, returns [`crate::Error::NotConnected`].
    pub async fn schedule(
        &self,
        exec: impl FnOnce() -> crate::Result<Box<dyn Operation>>,
    ) -> crate::Result<()> {
        // Wait for idle
        loop {
            let notify = self.change_notify.notified();
            tokio::pin!(notify);
            notify.as_mut().enable();
            {
                let mut lock = self.state.lock().unwrap();
                match *lock {
                    State::Disconnected => return Err(crate::Error::NotConnected),
                    State::Idle => {
                        // Locked on idle state, run
                        let op = exec()?;
                        *lock = State::Running {
                            op,
                            connected: true,
                        };
                        self.change_notify.notify_waiters();
                        return Ok(());
                    }
                    State::Running { .. } => {}
                }
            }
            notify.as_mut().await
        }
    }

    /// Wait for the current operation to finish or disconnect, and if disconnected, schedules an operation.
    ///
    /// Similar to [`Self::schedule`] but checks for disconnection instead. It's only
    /// intended to be used for the `connect` method.
    ///
    /// Returns `true` if exec was called and the connect operation has been scheduled, or `false`
    /// if it looks like we're connected already.
    pub async fn schedule_connect(
        &self,
        exec: impl FnOnce() -> crate::Result<Box<dyn Operation>>,
    ) -> crate::Result<bool> {
        loop {
            let notify = self.change_notify.notified();
            tokio::pin!(notify);
            notify.as_mut().enable();
            {
                let mut lock = self.state.lock().unwrap();
                match *lock {
                    State::Disconnected => {
                        // Locked on disconnect state, run
                        let op = exec()?;
                        *lock = State::Running {
                            op,
                            connected: false,
                        };
                        self.change_notify.notify_waiters();
                        return Ok(true);
                    }
                    State::Idle => return Ok(false),
                    State::Running { connected, .. } if connected => return Ok(false),
                    State::Running { .. } => {}
                }
            }
            notify.as_mut().await
        }
    }

    /// Common code for many of the `on_*` functions.
    fn exec_operation_cb(
        &self,
        name: &str,
        new_state: State,
        dispatch: impl FnOnce(Box<dyn Operation>) -> Result<(), OperationError>,
    ) -> Result<(), jni::errors::Error> {
        let mut lock = self.state.lock().unwrap();
        match std::mem::replace(&mut *lock, new_state) {
            State::Disconnected => {
                log::warn!("{name} called while disconnected");
                *lock = State::Disconnected;
            }
            State::Idle => {
                log::warn!("{name} called while idle");
            }
            State::Running { op, connected } => match dispatch(op) {
                Ok(()) => {}
                Err(OperationError::Jni(err)) => return Err(err),
                Err(OperationError::ReplaceOperation(op)) => {
                    *lock = State::Running { op, connected };
                }
            },
        }
        Ok(())
    }

    pub fn on_connected<'local>(
        &self,
        env: &mut Env<'local>,
        j_gatt: BluetoothGatt<'local>,
        status: jint,
    ) -> Result<(), jni::errors::Error> {
        self.exec_operation_cb("on_connected", State::Idle, |op| {
            op.on_connected(env, j_gatt, status)
        })
    }

    pub fn on_disconnected<'local>(
        &self,
        env: &mut Env<'local>,
        j_gatt: BluetoothGatt<'local>,
        status: jint,
    ) -> Result<(), jni::errors::Error> {
        self.exec_operation_cb("on_disconnected", State::Disconnected, |op| {
            op.on_disconnected(env, j_gatt, status)
        })
    }

    pub fn on_services_discovered<'local>(
        &self,
        env: &mut Env<'local>,
        j_gatt: BluetoothGatt<'local>,
        status: jint,
        services: &ServiceCache,
    ) -> Result<(), jni::errors::Error> {
        self.exec_operation_cb("on_services_discovered", State::Idle, |op| {
            op.on_services_discovered(env, j_gatt, status, services)
        })
    }

    pub fn on_mtu_changed<'local>(
        &self,
        env: &mut Env<'local>,
        j_gatt: BluetoothGatt<'local>,
        mtu: jint,
        status: jint,
    ) -> Result<(), jni::errors::Error> {
        self.exec_operation_cb("on_mtu_changed", State::Idle, |op| {
            op.on_mtu_changed(env, j_gatt, mtu, status)
        })
    }

    pub fn on_characteristic_read<'local>(
        &self,
        env: &mut Env<'local>,
        j_gatt: BluetoothGatt<'local>,
        j_characteristic: BluetoothGattCharacteristic<'local>,
        value: JByteArray<'local>,
        status: jint,
    ) -> Result<(), jni::errors::Error> {
        let char_uuid = j_characteristic.get_uuid(env)?.as_rust(env)?;
        let service = j_characteristic.get_service(env)?;
        let serv_uuid = service.get_uuid(env)?.as_rust(env)?;
        let key = BTAccessSource::Characteristic {
            service: serv_uuid,
            characteristic: char_uuid,
        };
        log::trace!("{key:?} read: {status:?}");

        let res = match check_gatt_code(status) {
            Ok(()) => Ok(env.convert_byte_array(value)?),
            Err(e) => Err(e),
        };

        self.exec_operation_cb("on_characteristic_read", State::Idle, |op| {
            op.on_characteristic_read(env, j_gatt, j_characteristic, key, res)
        })
    }

    pub fn on_characteristic_write<'local>(
        &self,
        env: &mut Env<'local>,
        j_gatt: BluetoothGatt<'local>,
        j_characteristic: BluetoothGattCharacteristic<'local>,
        status: jint,
    ) -> Result<(), jni::errors::Error> {
        let char_uuid = j_characteristic.get_uuid(env)?.as_rust(env)?;
        let service = j_characteristic.get_service(env)?;
        let serv_uuid = service.get_uuid(env)?.as_rust(env)?;
        let key = BTAccessSource::Characteristic {
            service: serv_uuid,
            characteristic: char_uuid,
        };
        log::trace!("{key:?} written: {status:?}");

        let res = check_gatt_code(status);

        self.exec_operation_cb("on_characteristic_write", State::Idle, |op| {
            op.on_characteristic_write(env, j_gatt, j_characteristic, key, res)
        })
    }

    pub fn on_descriptor_read<'local>(
        &self,
        env: &mut Env<'local>,
        j_gatt: BluetoothGatt<'local>,
        j_descriptor: BluetoothGattDescriptor<'local>,
        value: JByteArray<'local>,
        status: jint,
    ) -> Result<(), jni::errors::Error> {
        let desc_uuid = j_descriptor.get_uuid(env)?.as_rust(env)?;
        let j_characteristic = j_descriptor.get_characteristic(env)?;
        let char_uuid = j_characteristic.get_uuid(env)?.as_rust(env)?;
        let j_service = j_characteristic.get_service(env)?;
        let serv_uuid = j_service.get_uuid(env)?.as_rust(env)?;
        let key = BTAccessSource::Descriptor {
            service: serv_uuid,
            characteristic: char_uuid,
            descriptor: desc_uuid,
        };
        log::trace!("{key:?} read: {status:?}");

        let res = match check_gatt_code(status) {
            Ok(()) => Ok(env.convert_byte_array(value)?),
            Err(e) => Err(e),
        };

        self.exec_operation_cb("on_descriptor_read", State::Idle, |op| {
            op.on_descriptor_read(env, j_gatt, j_descriptor, key, res)
        })
    }

    pub fn on_descriptor_write<'local>(
        &self,
        env: &mut Env<'local>,
        j_gatt: BluetoothGatt<'local>,
        j_descriptor: BluetoothGattDescriptor<'local>,
        status: jint,
    ) -> Result<(), jni::errors::Error> {
        let desc_uuid = j_descriptor.get_uuid(env)?.as_rust(env)?;
        let j_characteristic = j_descriptor.get_characteristic(env)?;
        let char_uuid = j_characteristic.get_uuid(env)?.as_rust(env)?;
        let j_service = j_characteristic.get_service(env)?;
        let serv_uuid = j_service.get_uuid(env)?.as_rust(env)?;
        let key = BTAccessSource::Descriptor {
            service: serv_uuid,
            characteristic: char_uuid,
            descriptor: desc_uuid,
        };
        log::trace!("{key:?} write: {status:?}");

        let res = check_gatt_code(status);

        self.exec_operation_cb("on_descriptor_write", State::Idle, |op| {
            op.on_descriptor_write(env, j_gatt, j_descriptor, key, res)
        })
    }
}
