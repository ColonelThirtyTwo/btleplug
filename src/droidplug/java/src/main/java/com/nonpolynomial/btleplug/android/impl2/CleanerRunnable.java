package com.nonpolynomial.btleplug.android.impl2;

public class CleanerRunnable implements Runnable {
    private final long id;
    public CleanerRunnable(long id) {
        this.id = id;
    }

    @Override
    public void run() {
        clean(id);
    }
    private static native void clean(long id);

}
