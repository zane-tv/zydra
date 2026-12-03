// Copyright 2026 Zydra Contributors
// SPDX-License-Identifier: Apache-2.0

package android.provider;

import android.content.ContentResolver;
import com.zydra.runtime.ZydraRuntimeBridge;

public final class Settings {
    public static final class Secure {
        public static final String ANDROID_ID = "android_id";
        public static String getString(ContentResolver cr, String name) {
            if (ANDROID_ID.equals(name)) {
                ZydraRuntimeBridge b = ZydraRuntimeBridge.get();
                return b != null ? b.androidId : "0123456789abcdef";
            }
            return null;
        }
        public static int getInt(ContentResolver cr, String name, int def) { return def; }
        public static float getFloat(ContentResolver cr, String name, float def) { return def; }
    }

    public static final class Global {
        public static final String ANIMATOR_DURATION_SCALE = "animator_duration_scale";
        public static final String TRANSITION_ANIMATION_SCALE = "transition_animation_scale";
        public static final String WINDOW_ANIMATION_SCALE = "window_animation_scale";
        public static android.net.Uri getUriFor(String name) {
            return android.net.Uri.parse("content://settings/global/" + (name != null ? name : ""));
        }
        public static String getString(ContentResolver cr, String name) { return null; }
        public static int getInt(ContentResolver cr, String name, int def) { return def; }
        public static float getFloat(ContentResolver cr, String name, float def) { return def; }
        public static float getFloat(ContentResolver cr, String name) { return 1.0f; }
    }

    public static final class System {
        public static String getString(ContentResolver cr, String name) { return null; }
        public static int getInt(ContentResolver cr, String name, int def) { return def; }
        public static float getFloat(ContentResolver cr, String name, float def) { return def; }
    }
}
