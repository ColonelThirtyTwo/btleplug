//! Java classes provided by Android

use jni::{
    Env, bind_java_type,
    objects::{JIterator, JObject},
    refs::Reference as _,
    sys::jint,
};

/// Goes through a [`JIterator`], calling `func` for every object, with
/// each call inside of a new local frame.
///
/// Prevents accumulation of local references on the stack.
pub fn for_each_with_frame<E>(
    env: &mut Env,
    capacity: usize,
    iter: JIterator,
    mut func: impl FnMut(&mut Env, &JObject) -> Result<(), E>,
) -> Result<(), E>
where
    E: From<jni::errors::Error>,
{
    while let Some(obj) = iter.next(env)? {
        env.with_local_frame(capacity, |env| func(env, &obj))?;
        env.delete_local_ref(obj);
    }
    Ok(())
}

bind_java_type! {
    pub Context => android.content.Context,
    methods {
        fn get_system_service(name: JString) -> JObject,
        fn get_application_context() -> Context,
    },
}

bind_java_type! {
    pub BluetoothManager => android.bluetooth.BluetoothManager,
    type_map = {
        BluetoothAdapter => android.bluetooth.BluetoothAdapter,
    },
    methods {
        fn get_adapter() -> BluetoothAdapter,
    },
}

bind_java_type! {
    pub BluetoothAdapter => android.bluetooth.BluetoothAdapter,
    type_map {
        BluetoothLeScanner => android.bluetooth.le.BluetoothLeScanner,
        BluetoothDevice => android.bluetooth.BluetoothDevice,
    },
    methods {
        fn get_name() -> JString,
        fn get_bluetooth_le_scanner() -> BluetoothLeScanner,
        fn get_state() -> jint,
        fn get_remote_device(address: JString) -> BluetoothDevice,
        fn get_bonded_devices() -> JSet, // Set<BluetoothDevice>
    },
}

bind_java_type! {
    pub BluetoothDevice => android.bluetooth.BluetoothDevice,
    type_map {
        Context => android.content.Context,
        BluetoothGatt => android.bluetooth.BluetoothGatt,
        BluetoothGattCallback => android.bluetooth.BluetoothGattCallback,
        ParcelUuid => android.os.ParcelUuid,
    },
    methods {
        fn get_address() -> JString,
        fn get_name() -> JString,
        fn get_bond_state() -> jint,
        fn get_uuids() -> ParcelUuid[],
        fn connect_gatt(
            ctx: Context,
            auto_connect: jboolean,
            callback: BluetoothGattCallback,
            transport: jint,
        ) -> BluetoothGatt,
    }
}
pub const BLUETOOTH_DEVICE_TRANSPORT_LE: jint = 2;

bind_java_type! {
    pub BluetoothGatt => android.bluetooth.BluetoothGatt,
    type_map {
        BluetoothGattCharacteristic => android.bluetooth.BluetoothGattCharacteristic,
        BluetoothGattDescriptor => android.bluetooth.BluetoothGattDescriptor,
    },
    methods {
        fn disconnect(),
        fn discover_services() -> jboolean,
        fn get_services() -> JList,
        fn request_mtu(mtu: jint) -> jboolean,
        fn set_characteristic_notification(characteristic: BluetoothGattCharacteristic, enable: jboolean) -> jboolean,
        fn read_characteristic(chara: BluetoothGattCharacteristic) -> jboolean,
        fn write_characteristic(chara: BluetoothGattCharacteristic, value: jbyte[], write_type: jint) -> jint,
        fn read_descriptor(desc: BluetoothGattDescriptor) -> jboolean,
        fn write_descriptor(desc: BluetoothGattDescriptor, value: jbyte[]) -> jint,
        fn close(),
    },
}

pub const BLUETOOTH_PROFILE_STATE_CONNECTED: jint = 2;
pub const BLUETOOTH_PROFILE_STATE_DISCONNECTED: jint = 0;

pub const GATT_CONNECTION_CONGESTED: jint = 143;
pub const GATT_FAILURE: jint = 257;
pub const GATT_INSUFFICIENT_AUTHENTICATION: jint = 5;
pub const GATT_INSUFFICIENT_AUTHORIZATION: jint = 8;
pub const GATT_INSUFFICIENT_ENCRYPTION: jint = 15;
pub const GATT_INVALID_ATTRIBUTE_LENGTH: jint = 13;
pub const GATT_INVALID_OFFSET: jint = 7;
pub const GATT_READ_NOT_PERMITTED: jint = 2;
pub const GATT_REQUEST_NOT_SUPPORTED: jint = 6;
pub const GATT_SUCCESS: jint = 0;
pub const GATT_WRITE_NOT_PERMITTED: jint = 3;

/// Given a `GATT_*` constant, returns `Ok` for `GATT_SUCCESS` or an appropriate error for other values.
pub fn check_gatt_code(code: jint) -> crate::Result<()> {
    Err(match code {
        GATT_SUCCESS => return Ok(()),
        GATT_READ_NOT_PERMITTED => crate::Error::RuntimeError("Read not permitted".into()),
        GATT_WRITE_NOT_PERMITTED => crate::Error::RuntimeError("Write not permitted".into()),
        GATT_REQUEST_NOT_SUPPORTED => {
            crate::Error::RuntimeError("GATT request not supported".into())
        }
        GATT_INSUFFICIENT_AUTHENTICATION => crate::Error::RuntimeError(
            "Insufficient authentication. Device may need to be (re-)paired.".into(),
        ),
        GATT_INSUFFICIENT_AUTHORIZATION => crate::Error::RuntimeError(
            "Insufficient authorization. Device may need to be (re-)paired.".into(),
        ),
        GATT_INSUFFICIENT_ENCRYPTION => {
            crate::Error::RuntimeError("GATT Insufficient encryption".into())
        }
        GATT_CONNECTION_CONGESTED => crate::Error::RuntimeError("Connection congested".into()),
        GATT_INVALID_OFFSET => crate::Error::RuntimeError("Invalid offset".into()),
        GATT_INVALID_ATTRIBUTE_LENGTH => {
            crate::Error::RuntimeError("Invalid attribute length".into())
        }
        GATT_FAILURE => crate::Error::RuntimeError("GATT Failure".into()),
        v => crate::Error::RuntimeError(format!("Unrecognized GATT error: {v:?}")),
    })
}

bind_java_type! {
    pub BluetoothGattCallback => android.bluetooth.BluetoothGattCallback,
}

bind_java_type! {
    pub BluetoothGattService => android.bluetooth.BluetoothGattService,
    type_map {
        BluetoothGattCharacteristic => android.bluetooth.BluetoothGattCharacteristic,
        UUID => java.util.UUID,
    },
    methods {
        fn get_uuid() -> UUID,
        fn get_characteristics() -> JList,
        fn get_type() -> jint,
    },
}

bind_java_type! {
    pub BluetoothGattCharacteristic => android.bluetooth.BluetoothGattCharacteristic,
    type_map {
        BluetoothGattService => android.bluetooth.BluetoothGattService,
        BluetoothGattCharacteristic => android.bluetooth.BluetoothGattCharacteristic,
        UUID => java.util.UUID,
    },
    methods {
        fn get_service() -> BluetoothGattService,
        fn get_permissions() -> jint,
        fn get_properties() -> jint,
        fn get_uuid() -> UUID,
        fn get_descriptors() -> JList,
    },
}
pub const BLUETOOTH_GATT_CHARACTERISTIC_WRITE_TYPE_DEFAULT: jint = 2;
pub const BLUETOOTH_GATT_CHARACTERISTIC_WRITE_TYPE_NO_RESPONSE: jint = 1;

bind_java_type! {
    pub BluetoothGattDescriptor => android.bluetooth.BluetoothGattDescriptor,
    type_map {
        BluetoothGattCharacteristic => android.bluetooth.BluetoothGattCharacteristic,
        UUID => java.util.UUID,
    },
    methods {
        fn get_characteristic() -> BluetoothGattCharacteristic,
        fn get_uuid() -> UUID,
        fn get_permissions() -> jint,
    },
}

bind_java_type! {
    pub BluetoothLeScanner => android.bluetooth.le.BluetoothLeScanner,
    type_map = {
        ScanSettings => android.bluetooth.le.ScanSettings,
        ScanCallback => android.bluetooth.le.ScanCallback,
    },
    methods {
        fn start_scan(callback: ScanCallback),
        fn start_scan_with_opts {
            name = "startScan",
            sig = (
                filters: JList, // <ScanFilter>
                settings: ScanSettings,
                callback: ScanCallback,
            ),
        },
        fn stop_scan(callback: ScanCallback),
    },
}

bind_java_type! {
    pub ScanCallback => android.bluetooth.le.ScanCallback,
}

bind_java_type! {
    pub ScanSettings => android.bluetooth.le.ScanSettings,
}
pub const SCAN_SETTINGS_CALLBACK_TYPE_ALL_MATCHES: jint = 0x1;
pub const SCAN_SETTINGS_CALLBACK_TYPE_FIRST_MATCH: jint = 0x2;
pub const SCAN_SETTINGS_CALLBACK_TYPE_MATCH_LOST: jint = 0x4;

bind_java_type! {
    pub ScanSettingsBuilder => android.bluetooth.le.ScanSettings::Builder,
    type_map = {
        ScanSettings => android.bluetooth.le.ScanSettings,
    },
    constructors {
        fn new(),
    },
    methods {
        fn set_callback_type(typ: jint) -> ScanSettingsBuilder,
        fn build() -> ScanSettings,
    },
}

bind_java_type! {
    pub ScanFilter => android.bluetooth.le.ScanFilter,
}

bind_java_type! {
    pub ScanFilterBuilder => android.bluetooth.le.ScanFilter::Builder,
    type_map = {
        ParcelUuid => android.os.ParcelUuid,
        ScanFilter => android.bluetooth.le.ScanFilter,
    },
    constructors {
        fn new(),
    },
    methods {
        fn set_service_uuid(uuid: ParcelUuid) -> ScanFilterBuilder,
        fn build() -> ScanFilter,
    },
}

bind_java_type! {
    pub ScanResult => android.bluetooth.le.ScanResult,
    type_map = {
        BluetoothDevice => android.bluetooth.BluetoothDevice,
        ScanRecord => android.bluetooth.le.ScanRecord,
    },
    methods {
        fn get_device() -> BluetoothDevice,
        fn get_tx_power() -> jint,
        fn get_rssi() -> jint,
        fn get_scan_record() -> ScanRecord,
    },
}

bind_java_type!(
    pub ScanRecord => android.bluetooth.le.ScanRecord,
    type_map = {
        SparseArray => android.util.SparseArray,
    },
    methods {
        fn get_device_name() -> JString,
        fn get_manufacturer_specific_data() -> SparseArray, // SparseArray<byte[]>
        fn get_service_data() -> JMap, // Map<ParcelUuid, byte[]>
        fn get_service_uuids() -> JList, // List<ParcelUuid>
    },
);

bind_java_type!(
    pub SparseArray => android.util.SparseArray,
    methods {
        fn key_at(index: jint) -> jint,
        fn value_at(index: jint) -> JObject,
        fn size() -> jint,
    },
);

bind_java_type! {
    pub ParcelUuid => android.os.ParcelUuid,
    type_map {
        UUID => java.util.UUID,
    },
    constructors {
        fn from_java_uuid(UUID),
    },
    methods {
        fn to_string() -> JString,
        static fn from_string(uuid: JString) -> ParcelUuid,
        fn get_uuid() -> UUID,
    },
}

bind_java_type! {
    pub UUID => java.util.UUID,
    constructors {
        fn from_i64_pair(msb: jlong, lsb: jlong),
    },
    methods {
        fn to_string() -> JString,
        static fn from_string(name: JString) -> UUID,
        fn get_least_significant_bits() -> jlong,
        fn get_most_significant_bits() -> jlong,
    },
}

impl<'local> UUID<'local> {
    pub fn as_rust(&self, env: &Env<'local>) -> Result<uuid::Uuid, jni::errors::Error> {
        let msb = self.get_most_significant_bits(env)? as u64;
        let lsb = self.get_least_significant_bits(env)? as u64;
        Ok(uuid::Uuid::from_u64_pair(msb, lsb))
    }

    pub fn from_rust(env: &mut Env<'local>, uuid: uuid::Uuid) -> Result<Self, jni::errors::Error> {
        let (msb, lsb) = uuid.as_u64_pair();
        UUID::from_i64_pair(env, msb as i64, lsb as i64)
    }
}

bind_java_type! {
    pub ArrayList => java.util.ArrayList,
    is_instance_of {
        list: JList,
    },
    constructors {
        fn with_capacity(cap: jint),
    },
    methods {
        fn add(obj: JObject) -> jboolean,
    },
}

pub const BLUETOOTH_STATUS_CODE_ERROR_BLUETOOTH_NOT_ALLOWED: jint = 2;
pub const BLUETOOTH_STATUS_CODE_ERROR_BLUETOOTH_NOT_ENABLED: jint = 1;
pub const BLUETOOTH_STATUS_CODE_ERROR_DEVICE_NOT_BONDED: jint = 3;
pub const BLUETOOTH_STATUS_CODE_ERROR_GATT_WRITE_NOT_ALLOWED: jint = 200;
pub const BLUETOOTH_STATUS_CODE_ERROR_GATT_WRITE_REQUEST_BUSY: jint = 201;
pub const BLUETOOTH_STATUS_CODE_ERROR_MISSING_BLUETOOTH_CONNECT_PERMISSION: jint = 6;
pub const BLUETOOTH_STATUS_CODE_ERROR_PROFILE_SERVICE_NOT_BOUND: jint = 9;
//pub const BLUETOOTH_STATUS_CODE_ERROR_UNKNOWN: jint = jint::MAX;
//pub const BLUETOOTH_STATUS_CODE_FEATURE_NOT_CONFIGURED: jint = 30;
//pub const BLUETOOTH_STATUS_CODE_FEATURE_NOT_SUPPORTED: jint = 11;
//pub const BLUETOOTH_STATUS_CODE_FEATURE_SUPPORTED: jint = 10;
pub const BLUETOOTH_STATUS_CODE_SUCCESS: jint = 0;
pub fn check_bluetooth_status_code(code: jint) -> Result<(), crate::Error> {
    Err(match code {
        BLUETOOTH_STATUS_CODE_SUCCESS => return Ok(()),
        BLUETOOTH_STATUS_CODE_ERROR_BLUETOOTH_NOT_ALLOWED => crate::Error::PermissionDenied,
        BLUETOOTH_STATUS_CODE_ERROR_BLUETOOTH_NOT_ENABLED => {
            crate::Error::RuntimeError("Bluetooth not enabled".into())
        }
        BLUETOOTH_STATUS_CODE_ERROR_DEVICE_NOT_BONDED => crate::Error::NotConnected,
        BLUETOOTH_STATUS_CODE_ERROR_GATT_WRITE_NOT_ALLOWED => {
            crate::Error::RuntimeError("GATT write not allowed".into())
        }
        BLUETOOTH_STATUS_CODE_ERROR_GATT_WRITE_REQUEST_BUSY => {
            crate::Error::RuntimeError("GATT request busy".into())
        }
        BLUETOOTH_STATUS_CODE_ERROR_MISSING_BLUETOOTH_CONNECT_PERMISSION => {
            crate::Error::PermissionDenied
        }
        BLUETOOTH_STATUS_CODE_ERROR_PROFILE_SERVICE_NOT_BOUND => {
            crate::Error::RuntimeError("Profile service not bound".into())
        }
        _ => crate::Error::RuntimeError("Unknown GATT error".into()),
    })
}

pub(super) fn load_java_classes(
    env: &Env,
    ctx: &jni::refs::LoaderContext,
) -> Result<(), jni::errors::Error> {
    ContextAPI::get(env, ctx)?;
    BluetoothManagerAPI::get(env, ctx)?;
    BluetoothDeviceAPI::get(env, ctx)?;
    BluetoothGattAPI::get(env, ctx)?;
    BluetoothGattCallbackAPI::get(env, ctx)?;
    BluetoothGattCharacteristicAPI::get(env, ctx)?;
    BluetoothGattDescriptorAPI::get(env, ctx)?;
    BluetoothLeScannerAPI::get(env, ctx)?;
    ScanResultAPI::get(env, ctx)?;
    ScanRecordAPI::get(env, ctx)?;
    ScanSettingsAPI::get(env, ctx)?;
    ScanSettingsBuilderAPI::get(env, ctx)?;
    ScanFilterAPI::get(env, ctx)?;
    ScanFilterBuilderAPI::get(env, ctx)?;
    SparseArrayAPI::get(env, ctx)?;
    ParcelUuidAPI::get(env, ctx)?;
    ArrayListAPI::get(env, ctx)?;
    UUIDAPI::get(env, ctx)?;
    Ok(())
}
