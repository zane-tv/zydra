// Copyright 2026 Zydra Contributors
// SPDX-License-Identifier: Apache-2.0

package android.graphics;

import java.awt.TexturePaint;
import java.awt.geom.Rectangle2D;

public class BitmapShader extends Shader {
    private final Bitmap bitmap;
    public BitmapShader(Bitmap bitmap, TileMode tileX, TileMode tileY) {
        this.bitmap = bitmap;
    }
    @Override
    public java.awt.Paint toAwtPaint() {
        if (bitmap == null) return null;
        return new TexturePaint(bitmap.toAwtImage(), new Rectangle2D.Float(0, 0, bitmap.getWidth(), bitmap.getHeight()));
    }
}
