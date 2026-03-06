package android.content;

import java.util.HashMap;
import java.util.Map;
import java.util.Set;
import java.util.HashSet;

public class SharedPreferences {
    private final Map<String, Object> store = new HashMap<>();

    public String getString(String key, String defValue) {
        Object v = store.get(key);
        return v instanceof String ? (String) v : defValue;
    }

    public int getInt(String key, int defValue) {
        Object v = store.get(key);
        return v instanceof Integer ? (Integer) v : defValue;
    }

    public boolean getBoolean(String key, boolean defValue) {
        Object v = store.get(key);
        return v instanceof Boolean ? (Boolean) v : defValue;
    }

    public long getLong(String key, long defValue) {
        Object v = store.get(key);
        return v instanceof Long ? (Long) v : defValue;
    }

    public Set<String> getStringSet(String key, Set<String> defValues) {
        return defValues != null ? defValues : new HashSet<>();
    }

    public boolean contains(String key) { return store.containsKey(key); }
    public Map<String, ?> getAll() { return new HashMap<>(store); }

    public Editor edit() { return new Editor(store); }

    public static class Editor {
        private final Map<String, Object> store;
        public Editor(Map<String, Object> store) { this.store = store; }
        public Editor putString(String key, String value) { store.put(key, value); return this; }
        public Editor putInt(String key, int value) { store.put(key, value); return this; }
        public Editor putBoolean(String key, boolean value) { store.put(key, value); return this; }
        public Editor putLong(String key, long value) { store.put(key, value); return this; }
        public Editor remove(String key) { store.remove(key); return this; }
        public Editor clear() { store.clear(); return this; }
        public boolean commit() { return true; }
        public void apply() {}
    }
}
