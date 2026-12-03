// Copyright 2026 Zydra Contributors
// SPDX-License-Identifier: Apache-2.0

package android.graphics;

public class Shader {
    public enum TileMode { CLAMP, REPEAT, MIRROR, DECAL }
    protected Matrix localMatrix;

    public boolean getLocalMatrix(Matrix localM) {
        if (localMatrix == null) return false;
        localM.set(localMatrix);
        return true;
    }

    public void setLocalMatrix(Matrix localM) {
        this.localMatrix = localM != null ? new Matrix(localM) : null;
    }

    public java.awt.Paint toAwtPaint() { return null; }
}
