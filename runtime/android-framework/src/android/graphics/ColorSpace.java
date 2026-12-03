// Copyright 2026 Zydra Contributors
// SPDX-License-Identifier: Apache-2.0

package android.graphics;

import java.util.*;

public abstract class ColorSpace {
    public enum Named {
        SRGB, LINEAR_SRGB, EXTENDED_SRGB, LINEAR_EXTENDED_SRGB,
        BT709, BT2020, DCI_P3, DISPLAY_P3, NTSC_1953, SMPTE_C,
        ADOBE_RGB, PRO_PHOTO_RGB, ACES, ACESCG, CIE_XYZ, CIE_LAB,
        BT2020_HLG, BT2020_PQ
    }

    public enum Model {
        RGB(3), XYZ(3), LAB(3), CMYK(4);
        private final int mComponentCount;
        Model(int c) { mComponentCount = c; }
        public int getComponentCount() { return mComponentCount; }
    }

    public static class Rgb extends ColorSpace {
        public static class TransferParameters {
            public final double a, b, c, d, e, f, g;
            public TransferParameters(double a, double b, double c, double d, double g) {
                this(a, b, c, d, 0, 0, g);
            }
            public TransferParameters(double a, double b, double c, double d, double e, double f, double g) {
                this.a = a; this.b = b; this.c = c; this.d = d; this.e = e; this.f = f; this.g = g;
            }
        }

        private final float[] primaries;
        private final float[] whitePoint;
        private final TransferParameters transferParameters;

        public Rgb(String name, float[] toXYZ, java.util.function.DoubleUnaryOperator oetf, java.util.function.DoubleUnaryOperator eotf) {
            super(name, Model.RGB, -1);
            this.primaries = new float[] { 0.64f, 0.33f, 0.30f, 0.60f, 0.15f, 0.06f };
            this.whitePoint = new float[] { 0.3127f, 0.3290f };
            this.transferParameters = new TransferParameters(1.0 / 1.055, 0.055 / 1.055, 1.0 / 12.92, 0.04045, 2.4);
        }

        public Rgb(String name, float[] primaries, float[] whitePoint, TransferParameters function) {
            super(name, Model.RGB, -1);
            this.primaries = primaries != null ? primaries.clone() : new float[6];
            this.whitePoint = whitePoint != null ? whitePoint.clone() : new float[] { 0.3127f, 0.3290f };
            this.transferParameters = function;
        }

        public Rgb(String name, float[] toXYZ, TransferParameters function) {
            super(name, Model.RGB, -1);
            this.primaries = new float[] { 0.64f, 0.33f, 0.30f, 0.60f, 0.15f, 0.06f };
            this.whitePoint = new float[] { 0.3127f, 0.3290f };
            this.transferParameters = function;
        }

        public Rgb(String name, float[] primaries, float[] whitePoint, double gamma) {
            this(name, primaries, whitePoint, new TransferParameters(1, 0, 0, 0, gamma));
        }

        public float[] getPrimaries() { return primaries.clone(); }
        public float[] getWhitePoint() { return whitePoint.clone(); }
        public TransferParameters getTransferParameters() { return transferParameters; }
        public java.util.function.DoubleUnaryOperator getOetf() { return x -> x; }
        public java.util.function.DoubleUnaryOperator getEotf() { return x -> x; }
        public float[] getTransform() { return new float[] { 1,0,0, 0,1,0, 0,0,1 }; }
        public float[] getInverseTransform() { return new float[] { 1,0,0, 0,1,0, 0,0,1 }; }
        @Override public boolean isWideGamut() { return false; }
        @Override public float getMinValue(int component) { return 0f; }
        @Override public float getMaxValue(int component) { return 1f; }
        @Override public float[] toXyz(float[] v) { return v; }
        @Override public float[] fromXyz(float[] v) { return v; }
    }

    private static final Map<Named, ColorSpace> NAMED = new EnumMap<>(Named.class);
    static {
        for (Named n : Named.values()) {
            NAMED.put(n, new Rgb(n.name(), new float[] { 0.64f, 0.33f, 0.30f, 0.60f, 0.15f, 0.06f },
                    new float[] { 0.3127f, 0.3290f }, 2.2));
        }
    }

    private final String name;
    private final Model model;
    private final int id;

    ColorSpace(String name, Model model, int id) {
        this.name = name != null ? name : "sRGB";
        this.model = model != null ? model : Model.RGB;
        this.id = id;
    }

    public static ColorSpace get(Named name) {
        return NAMED.getOrDefault(name, NAMED.get(Named.SRGB));
    }

    public static ColorSpace getFromDataSpace(int dataSpace) {
        return get(Named.SRGB);
    }

    public String getName() { return name; }
    public Model getModel() { return model; }
    public int getComponentCount() { return model.getComponentCount(); }
    public int getId() { return id; }
    public boolean isSrgb() { return this == NAMED.get(Named.SRGB); }
    public abstract boolean isWideGamut();
    public abstract float getMinValue(int component);
    public abstract float getMaxValue(int component);
    public abstract float[] toXyz(float[] v);
    public abstract float[] fromXyz(float[] v);
}
