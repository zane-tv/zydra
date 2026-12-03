// Copyright 2026 Zydra Contributors
// SPDX-License-Identifier: Apache-2.0

package android.os;

public class Binder implements IBinder {
    private String mDescriptor;
    private IInterface mOwner;

    public Binder() {}
    public Binder(String descriptor) { this.mDescriptor = descriptor; }

    public void attachInterface(IInterface owner, String descriptor) {
        this.mOwner = owner;
        this.mDescriptor = descriptor;
    }

    public static int getCallingPid() { return Process.myPid(); }
    public static int getCallingUid() { return Process.myUid(); }
    public static long clearCallingIdentity() { return 0L; }
    public static void restoreCallingIdentity(long token) {}

    @Override public String getInterfaceDescriptor() { return mDescriptor; }
    @Override public boolean pingBinder() { return true; }
    @Override public boolean isBinderAlive() { return true; }
    @Override public IInterface queryLocalInterface(String descriptor) {
        return (mDescriptor != null && mDescriptor.equals(descriptor)) ? mOwner : null;
    }
    @Override public boolean transact(int code, Parcel data, Parcel reply, int flags) throws RemoteException { return false; }
    @Override public void linkToDeath(DeathRecipient recipient, int flags) {}
    @Override public boolean unlinkToDeath(DeathRecipient recipient, int flags) { return true; }
}
