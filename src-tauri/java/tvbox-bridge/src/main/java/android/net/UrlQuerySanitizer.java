package android.net;

import java.net.URLDecoder;
import java.nio.charset.StandardCharsets;
import java.util.LinkedHashMap;
import java.util.Map;
import java.util.Set;

public class UrlQuerySanitizer {
    private final Map<String, String> params = new LinkedHashMap<>();
    private boolean allowUnregistered = false;

    public UrlQuerySanitizer() {}

    public UrlQuerySanitizer(String url) {
        parseUrl(url);
    }

    public void setAllowUnregisteredParamaters(boolean allow) {
        this.allowUnregistered = allow;
    }

    public void setUnregisteredParameterValueSanitizer(ValueSanitizer sanitizer) {}

    public void parseUrl(String url) {
        params.clear();
        if (url == null) return;
        int idx = url.indexOf('?');
        String query = idx >= 0 ? url.substring(idx + 1) : url;
        for (String pair : query.split("&")) {
            int eq = pair.indexOf('=');
            if (eq > 0) {
                try {
                    String key = URLDecoder.decode(pair.substring(0, eq), StandardCharsets.UTF_8.name());
                    String val = URLDecoder.decode(pair.substring(eq + 1), StandardCharsets.UTF_8.name());
                    params.put(key, val);
                } catch (Exception ignored) {}
            }
        }
    }

    public String getValue(String parameter) {
        return params.get(parameter);
    }

    public Set<String> getParameterSet() {
        return params.keySet();
    }

    public boolean hasParameter(String parameter) {
        return params.containsKey(parameter);
    }

    public interface ValueSanitizer {
        String sanitize(String value);
    }

    public static final ValueSanitizer getAllIllegal() {
        return value -> "";
    }

    public static final ValueSanitizer getAllButNulAndAngleBracketsLegal() {
        return value -> value;
    }
}
