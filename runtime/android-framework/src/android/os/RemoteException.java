// Copyright 2026 Zydra Contributors
// SPDX-License-Identifier: Apache-2.0

package android.os;

public class RemoteException extends android.util.AndroidException {
    public RemoteException() { super(); }
    public RemoteException(String message) { super(message); }
    public RuntimeException rethrowFromSystemServer() { return new RuntimeException(this); }
    public RuntimeException rethrowAsRuntimeException() { return new RuntimeException(this); }
}
