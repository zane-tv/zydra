// Copyright 2026 Zydra Contributors
// SPDX-License-Identifier: Apache-2.0

package android.graphics;

public class Color {
    public static final int BLACK = 0xFF000000;
    public static final int DKGRAY = 0xFF444444;
    public static final int GRAY = 0xFF888888;
    public static final int LTGRAY = 0xFFCCCCCC;
    public static final int WHITE = 0xFFFFFFFF;
    public static final int RED = 0xFFFF0000;
    public static final int GREEN = 0xFF00FF00;
    public static final int BLUE = 0xFF0000FF;
    public static final int YELLOW = 0xFFFFFF00;
    public static final int CYAN = 0xFF00FFFF;
    public static final int MAGENTA = 0xFFFF00FF;
    public static final int TRANSPARENT = 0;

    public static int alpha(int color) { return color >>> 24; }
    public static int red(int color) { return (color >> 16) & 0xFF; }
    public static int green(int color) { return (color >> 8) & 0xFF; }
    public static int blue(int color) { return color & 0xFF; }

    public static int rgb(int red, int green, int blue) {
        return 0xFF000000 | ((red & 0xFF) << 16) | ((green & 0xFF) << 8) | (blue & 0xFF);
    }

    public static int rgb(float red, float green, float blue) {
        return rgb((int) (red * 255f + 0.5f), (int) (green * 255f + 0.5f), (int) (blue * 255f + 0.5f));
    }

    public static int argb(int alpha, int red, int green, int blue) {
        return ((alpha & 0xFF) << 24) | ((red & 0xFF) << 16) | ((green & 0xFF) << 8) | (blue & 0xFF);
    }

    public static int argb(float alpha, float red, float green, float blue) {
        return argb((int) (alpha * 255f + 0.5f), (int) (red * 255f + 0.5f),
                (int) (green * 255f + 0.5f), (int) (blue * 255f + 0.5f));
    }

    public static float luminance(int color) {
        double r = red(color) / 255.0;
        double g = green(color) / 255.0;
        double b = blue(color) / 255.0;
        return (float) (0.2126 * r + 0.7152 * g + 0.0722 * b);
    }

    public static int parseColor(String colorString) {
        if (colorString == null || colorString.isEmpty()) throw new IllegalArgumentException("Unknown color");
        if (colorString.charAt(0) == '#') {
            long color = Long.parseLong(colorString.substring(1), 16);
            if (colorString.length() == 7) color |= 0xFF000000L;
            else if (colorString.length() != 9) throw new IllegalArgumentException("Unknown color: " + colorString);
            return (int) color;
        }
        return switch (colorString.toLowerCase(java.util.Locale.ROOT)) {
            case "black" -> BLACK;
            case "darkgray", "darkgrey" -> DKGRAY;
            case "gray", "grey" -> GRAY;
            case "lightgray", "lightgrey" -> LTGRAY;
            case "white" -> WHITE;
            case "red" -> RED;
            case "green" -> GREEN;
            case "blue" -> BLUE;
            case "yellow" -> YELLOW;
            case "cyan" -> CYAN;
            case "magenta" -> MAGENTA;
            case "transparent" -> TRANSPARENT;
            default -> throw new IllegalArgumentException("Unknown color: " + colorString);
        };
    }

    public static void RGBToHSV(int red, int green, int blue, float[] hsv) {
        java.awt.Color.RGBtoHSB(red, green, blue, hsv);
        hsv[0] *= 360f;
    }

    public static void colorToHSV(int color, float[] hsv) {
        RGBToHSV(red(color), green(color), blue(color), hsv);
    }

    public static int HSVToColor(float[] hsv) {
        return HSVToColor(0xFF, hsv);
    }

    public static int HSVToColor(int alpha, float[] hsv) {
        int rgb = java.awt.Color.HSBtoRGB(hsv[0] / 360f, hsv[1], hsv[2]) & 0x00FFFFFF;
        return ((alpha & 0xFF) << 24) | rgb;
    }

    public static java.awt.Color toAwt(int argb) {
        return new java.awt.Color(argb, true);
    }
}
