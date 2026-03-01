package com.nonpolynomial.btleplug.android.impl2;

import android.bluetooth.BluetoothGatt;
import android.bluetooth.BluetoothGattCharacteristic;
import android.bluetooth.BluetoothGattDescriptor;

import androidx.annotation.NonNull;

public class BPGattCallback extends android.bluetooth.BluetoothGattCallback {
    private final long handle;
    public BPGattCallback(long handle) {
        this.handle = handle;
    }

    @Override
    public void onConnectionStateChange(BluetoothGatt gatt, int status, int newState) {
        nOnConnectionStateChanged(handle, gatt, status, newState);
    }

    @Override
    public void onServicesDiscovered(BluetoothGatt gatt, int status) {
        nOnServicesDiscovered(handle, gatt, status);
    }

    @Override
    public void onServiceChanged(@NonNull BluetoothGatt gatt) {
        nOnServicesChanged(handle);
    }

    @Override
    public void onMtuChanged(BluetoothGatt gatt, int mtu, int status) {
        nOnMtuChanged(handle, gatt, mtu, status);
    }

    @Override
    public void onCharacteristicChanged(@NonNull BluetoothGatt gatt, @NonNull BluetoothGattCharacteristic characteristic, @NonNull byte[] value) {
        nOnCharacteristicChanged(handle, gatt, characteristic, value);
    }

    @Override
    public void onCharacteristicRead(@NonNull BluetoothGatt gatt, @NonNull BluetoothGattCharacteristic characteristic, @NonNull byte[] value, int status) {
        nOnCharacteristicRead(handle, gatt, characteristic, value, status);
    }

    @Override
    public void onCharacteristicWrite(BluetoothGatt gatt, BluetoothGattCharacteristic characteristic, int status) {
        nOnCharacteristicWrite(handle, gatt, characteristic, status);
    }

    @Override
    public void onDescriptorRead(@NonNull BluetoothGatt gatt, @NonNull BluetoothGattDescriptor descriptor, int status, @NonNull byte[] value) {
        nOnDescriptorRead(handle, gatt, descriptor, value, status);
    }

    @Override
    public void onDescriptorWrite(BluetoothGatt gatt, BluetoothGattDescriptor descriptor, int status) {
        nOnDescriptorWrite(handle, gatt, descriptor, status);
    }

    private native void nOnConnectionStateChanged(long handle, BluetoothGatt gatt, int status, int newState);
    private native void nOnServicesDiscovered(long handle, BluetoothGatt gatt, int status);
    private native void nOnServicesChanged(long handle);
    private native void nOnMtuChanged(long handle, BluetoothGatt gatt, int mtu, int status);
    private native void nOnCharacteristicChanged(long handle, BluetoothGatt gatt, BluetoothGattCharacteristic characteristic, byte[] value);
    private native void nOnCharacteristicRead(long handle, BluetoothGatt gatt, BluetoothGattCharacteristic characteristic, byte[] value, int status);
    private native void nOnCharacteristicWrite(long handle, BluetoothGatt gatt, BluetoothGattCharacteristic characteristic, int status);
    private native void nOnDescriptorRead(long handle, BluetoothGatt gatt, BluetoothGattDescriptor desc, byte[] value, int status);
    private native void nOnDescriptorWrite(long handle, BluetoothGatt gatt, BluetoothGattDescriptor desc, int status);
}
