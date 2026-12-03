// Copyright 2026 Zydra Contributors
// SPDX-License-Identifier: Apache-2.0

package android.graphics.fonts;

import java.util.*;

public final class FontFamily {
    private final List<Font> fonts;

    private FontFamily(List<Font> fonts) {
        this.fonts = Collections.unmodifiableList(new ArrayList<>(fonts));
    }

    public Font getFont(int index) { return fonts.get(index); }
    public int getSize() { return fonts.size(); }

    public static final class Builder {
        private final List<Font> fonts = new ArrayList<>();

        public Builder(Font font) {
            if (font != null) fonts.add(font);
        }

        public Builder addFont(Font font) {
            if (font != null) fonts.add(font);
            return this;
        }

        public FontFamily build() {
            return new FontFamily(fonts);
        }
    }
}
