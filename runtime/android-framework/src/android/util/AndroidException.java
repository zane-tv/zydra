// Copyright 2026 Zydra Contributors
// SPDX-License-Identifier: Apache-2.0

package android.util;

public class AndroidException extends Exception {
    public AndroidException() { super(); }
    public AndroidException(String name) { super(name); }
    public AndroidException(String name, Throwable cause) { super(name, cause); }
    public AndroidException(Exception cause) { super(cause); }
}
