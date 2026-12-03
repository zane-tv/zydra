// Copyright 2026 Zydra Contributors
// SPDX-License-Identifier: Apache-2.0

package android.content;

import java.util.*;

public class IntentFilter {
    private final List<String> actions = new ArrayList<>();
    private final List<String> categories = new ArrayList<>();

    public IntentFilter() {}
    public IntentFilter(String action) { addAction(action); }
    public void addAction(String action) { if (action != null) actions.add(action); }
    public void addCategory(String category) { if (category != null) categories.add(category); }
    public void addDataScheme(String scheme) {}
    public int countActions() { return actions.size(); }
    public String getAction(int index) { return actions.get(index); }
    public boolean hasAction(String action) { return actions.contains(action); }
}
