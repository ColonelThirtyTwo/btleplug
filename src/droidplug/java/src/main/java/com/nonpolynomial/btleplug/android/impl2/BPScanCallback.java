package com.nonpolynomial.btleplug.android.impl2;

import android.bluetooth.le.ScanResult;
import android.util.Log;

public class BPScanCallback extends android.bluetooth.le.ScanCallback {
    private final long handle;

    public BPScanCallback(long handle) {
        this.handle = handle;
    }

    @Override
    public void onScanResult(int callbackType, ScanResult result) {
        Log.d("BPScanCallback", "Scan result: " + result.toString());
        nOnScanResult(handle, callbackType, result);
    }

    @Override
    public void onScanFailed(int errorCode) {
        nOnScanFailed(handle, errorCode);
    }

    private native void nOnScanResult(long handle, int callbackType, ScanResult result);
    private native void nOnScanFailed(long handle, int errorCode);
}
