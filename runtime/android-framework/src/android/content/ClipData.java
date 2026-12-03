// Copyright 2026 Zydra Contributors
// SPDX-License-Identifier: Apache-2.0

package android.content;

public class ClipData {
    public static class Item {
        private final CharSequence text;
        public Item(CharSequence text) { this.text = text; }
        public CharSequence getText() { return text; }
    }
    private final Item item;
    public ClipData(CharSequence label, String[] mimeTypes, Item item) { this.item = item; }
    public static ClipData newPlainText(CharSequence label, CharSequence text) {
        return new ClipData(label, new String[] { "text/plain" }, new Item(text));
    }
    public int getItemCount() { return item != null ? 1 : 0; }
    public Item getItemAt(int index) { return item; }
}
