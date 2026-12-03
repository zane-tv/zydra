// Copyright 2026 Zydra Contributors
// SPDX-License-Identifier: Apache-2.0

package android.graphics;

import android.content.res.Resources;
import java.awt.image.BufferedImage;
import java.io.*;
import javax.imageio.ImageIO;

public class BitmapFactory {
    public static class Options {
        public Bitmap inBitmap;
        public boolean inMutable;
        public boolean inJustDecodeBounds;
        public int inSampleSize = 1;
        public Bitmap.Config inPreferredConfig = Bitmap.Config.ARGB_8888;
        public boolean inScaled = true;
        public int inDensity;
        public int inTargetDensity;
        public int inScreenDensity;
        public int outWidth = -1;
        public int outHeight = -1;
        public String outMimeType;
    }

    public static Bitmap decodeByteArray(byte[] data, int offset, int length) {
        return decodeByteArray(data, offset, length, null);
    }

    public static Bitmap decodeByteArray(byte[] data, int offset, int length, Options opts) {
        if (data == null || length <= 0) return null;
        return decodeStream(new ByteArrayInputStream(data, offset, length), null, opts);
    }

    public static Bitmap decodeStream(InputStream is) {
        return decodeStream(is, null, null);
    }

    public static Bitmap decodeStream(InputStream is, Rect outPadding, Options opts) {
        if (is == null) return null;
        try {
            BufferedImage img = ImageIO.read(is);
            if (img == null) return null;
            BufferedImage argb = new BufferedImage(img.getWidth(), img.getHeight(), BufferedImage.TYPE_INT_ARGB);
            var g = argb.createGraphics();
            g.drawImage(img, 0, 0, null);
            g.dispose();
            if (opts != null) {
                opts.outWidth = argb.getWidth();
                opts.outHeight = argb.getHeight();
                opts.outMimeType = "image/png";
                if (opts.inJustDecodeBounds) return null;
            }
            return new Bitmap(argb, Bitmap.Config.ARGB_8888);
        } catch (Throwable e) {
            return null;
        }
    }

    public static Bitmap decodeFile(String pathName) {
        return decodeFile(pathName, null);
    }

    public static Bitmap decodeFile(String pathName, Options opts) {
        if (pathName == null) return null;
        try (InputStream is = new FileInputStream(pathName)) {
            return decodeStream(is, null, opts);
        } catch (Throwable e) {
            return null;
        }
    }

    public static Bitmap decodeResource(Resources res, int id) {
        return decodeResource(res, id, null);
    }

    public static Bitmap decodeResource(Resources res, int id, Options opts) {
        if (res == null) return null;
        try (InputStream is = res.openRawResource(id)) {
            return decodeStream(is, null, opts);
        } catch (Throwable e) {
            return null;
        }
    }
}
