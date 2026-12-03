// Copyright 2026 Zydra Contributors
// SPDX-License-Identifier: Apache-2.0

package android.text.style;

import android.os.LocaleList;
import android.text.TextPaint;
import java.util.Locale;

public class LocaleSpan extends MetricAffectingSpan {
    private final LocaleList locales;
    public LocaleSpan(Locale locale) { this.locales = locale != null ? new LocaleList(locale) : LocaleList.getEmptyLocaleList(); }
    public LocaleSpan(LocaleList locales) { this.locales = locales != null ? locales : LocaleList.getEmptyLocaleList(); }
    public Locale getLocale() { return locales.isEmpty() ? null : locales.get(0); }
    public LocaleList getLocales() { return locales; }
    @Override public void updateDrawState(TextPaint paint) {}
    @Override public void updateMeasureState(TextPaint paint) {}
}
