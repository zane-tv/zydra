// Copyright 2026 Zydra Contributors
// SPDX-License-Identifier: Apache-2.0

package android.os;

import com.zydra.runtime.ZydraRuntimeBridge;

public class Build {
    public static final String UNKNOWN = "unknown";
    public static String ID = "AP2A.240905.003";
    public static String DISPLAY = "AP2A.240905.003";
    public static String PRODUCT = "shiba";
    public static String DEVICE = "shiba";
    public static String BOARD = "shiba";
    public static String CPU_ABI = "arm64-v8a";
    public static String CPU_ABI2 = "";
    public static String MANUFACTURER = "Google";
    public static String BRAND = "google";
    public static String MODEL = "Pixel 8";
    public static String BOOTLOADER = "zydra-1.0";
    public static String HARDWARE = "shiba";
    public static String SKU = "GKWS6";
    public static String ODM_SKU = "GKWS6";
    public static String SOC_MANUFACTURER = "Apple";
    public static String SOC_MODEL = "Apple Silicon";
    public static String SERIAL = "ZYDRA0001";
    public static String[] SUPPORTED_ABIS = new String[] { "arm64-v8a" };
    public static String[] SUPPORTED_32_BIT_ABIS = new String[0];
    public static String[] SUPPORTED_64_BIT_ABIS = new String[] { "arm64-v8a" };
    public static String TYPE = "user";
    public static String TAGS = "release-keys";
    public static String FINGERPRINT = "google/shiba/shiba:14/AP2A.240905.003/12231197:user/release-keys";
    public static long TIME = 1725494400000L;
    public static String USER = "android-build";
    public static String HOST = "zydra";

    static {
        refreshFromBridge();
    }

    public static void refreshFromBridge() {
        ZydraRuntimeBridge b = ZydraRuntimeBridge.get();
        if (b != null) {
            MODEL = b.model;
            MANUFACTURER = b.manufacturer;
            BRAND = b.brand;
            DEVICE = b.device;
            PRODUCT = b.device;
            BOARD = b.device;
            HARDWARE = b.device;
            FINGERPRINT = b.fingerprint;
            SERIAL = b.serial;
        }
    }

    public static String getSerial() {
        return SERIAL;
    }

    public static String getRadioVersion() {
        return "g5300q-240621-240809-B-12203948";
    }

    public static class VERSION {
        public static String INCREMENTAL = "12231197";
        public static String RELEASE = "14";
        public static String RELEASE_OR_CODENAME = "14";
        public static String RELEASE_OR_PREVIEW_DISPLAY = "14";
        public static String BASE_OS = "";
        public static String SECURITY_PATCH = "2024-09-05";
        public static int MEDIA_PERFORMANCE_CLASS = 34;
        public static String SDK = "34";
        public static int SDK_INT = 34;
        public static int PREVIEW_SDK_INT = 0;
        public static String CODENAME = "REL";
    }

    public static class VERSION_CODES {
        public static final int CUR_DEVELOPMENT = 10000;
        public static final int BASE = 1;
        public static final int CUPCAKE = 3;
        public static final int DONUT = 4;
        public static final int ECLAIR = 5;
        public static final int FROYO = 8;
        public static final int GINGERBREAD = 9;
        public static final int HONEYCOMB = 11;
        public static final int ICE_CREAM_SANDWICH = 14;
        public static final int JELLY_BEAN = 16;
        public static final int JELLY_BEAN_MR1 = 17;
        public static final int JELLY_BEAN_MR2 = 18;
        public static final int KITKAT = 19;
        public static final int LOLLIPOP = 21;
        public static final int LOLLIPOP_MR1 = 22;
        public static final int M = 23;
        public static final int N = 24;
        public static final int N_MR1 = 25;
        public static final int O = 26;
        public static final int O_MR1 = 27;
        public static final int P = 28;
        public static final int Q = 29;
        public static final int R = 30;
        public static final int S = 31;
        public static final int S_V2 = 32;
        public static final int TIRAMISU = 33;
        public static final int UPSIDE_DOWN_CAKE = 34;
        public static final int VANILLA_ICE_CREAM = 35;
    }
}
