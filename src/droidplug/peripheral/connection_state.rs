use std::{
    collections::{BTreeMap, BTreeSet},
    sync::atomic::AtomicU16,
};

use jni::refs::Global;
use std::sync::Mutex;
use tokio::sync::broadcast;

use crate::{
    api::{Service, ValueNotification},
    droidplug::{
        android_bluetooth::{BluetoothGattCharacteristic, BluetoothGattDescriptor},
        peripheral::{BTAccessSource, operation::StateSlot},
    },
};

/// Connection state, accessible via the peripheral and attached to the `BPGattCallback`.
///
/// Should NOT contain a reference to the `BPGattCallback` or the `BluetoothGatt` that contains
/// it, otherwise it will form a circular reference and never be freed.
pub(super) struct ConnectionState {
    /// Current state of the client, including current operation
    pub state: StateSlot,
    /// Available services and characteristics, updateable
    pub services: Mutex<ServiceCache>,
    /// Incoming notifications
    pub notifications: broadcast::Sender<ValueNotification>,
    /// Current MTU
    pub mtu: AtomicU16,
}

impl Default for ConnectionState {
    fn default() -> Self {
        Self {
            state: Default::default(),
            services: Default::default(),
            notifications: broadcast::channel(32).0,
            mtu: AtomicU16::new(0),
        }
    }
}

/// Cache of the peripherals list from android
#[derive(Default)]
pub(super) struct ServiceCache {
    /// BTLEPlug Services
    pub services: BTreeSet<Service>,
    /// Map of Java [`BluetoothGattCharacteristic`] from their UUIDs
    pub j_characteristics: BTreeMap<BTAccessSource, Global<BluetoothGattCharacteristic<'static>>>,
    /// Map of Java [`BluetoothGattDescriptor`] from their UUIDs
    pub j_descriptors: BTreeMap<BTAccessSource, Global<BluetoothGattDescriptor<'static>>>,
}
