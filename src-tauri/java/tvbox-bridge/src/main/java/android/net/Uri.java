package android.net;

import java.net.URI;
import java.net.URLDecoder;
import java.net.URLEncoder;
import java.util.LinkedHashMap;
import java.util.Map;

public class Uri {
    private final String uriString;
    private URI javaUri;

    private Uri(String uriString) {
        this.uriString = uriString;
        try {
            this.javaUri = new URI(uriString);
        } catch (Exception e) {
            this.javaUri = null;
        }
    }

    public static Uri parse(String uriString) {
        return new Uri(uriString != null ? uriString : "");
    }

    public String getScheme() {
        return javaUri != null ? javaUri.getScheme() : null;
    }

    public String getHost() {
        return javaUri != null ? javaUri.getHost() : null;
    }

    public int getPort() {
        return javaUri != null ? javaUri.getPort() : -1;
    }

    public String getPath() {
        return javaUri != null ? javaUri.getPath() : null;
    }

    public String getQuery() {
        return javaUri != null ? javaUri.getQuery() : null;
    }

    public String getFragment() {
        return javaUri != null ? javaUri.getFragment() : null;
    }

    public String getAuthority() {
        return javaUri != null ? javaUri.getAuthority() : null;
    }

    public String getLastPathSegment() {
        String path = getPath();
        if (path == null || path.isEmpty()) return null;
        String[] segments = path.split("/");
        for (int i = segments.length - 1; i >= 0; i--) {
            if (!segments[i].isEmpty()) return segments[i];
        }
        return null;
    }

    public String getQueryParameter(String key) {
        String query = getQuery();
        if (query == null || key == null) return null;
        for (String param : query.split("&")) {
            String[] kv = param.split("=", 2);
            try {
                if (URLDecoder.decode(kv[0], "UTF-8").equals(key)) {
                    return kv.length > 1 ? URLDecoder.decode(kv[1], "UTF-8") : "";
                }
            } catch (Exception ignored) {
                if (kv[0].equals(key)) {
                    return kv.length > 1 ? kv[1] : "";
                }
            }
        }
        return null;
    }

    @Override
    public String toString() {
        return uriString;
    }

    public String encode(String s) {
        try {
            return URLEncoder.encode(s, "UTF-8");
        } catch (Exception e) {
            return s;
        }
    }

    public static String decode(String s) {
        try {
            return URLDecoder.decode(s, "UTF-8");
        } catch (Exception e) {
            return s;
        }
    }

    public static class Builder {
        private String scheme;
        private String authority;
        private String path = "";
        private final Map<String, String> queryParams = new LinkedHashMap<>();

        public Builder scheme(String scheme) { this.scheme = scheme; return this; }
        public Builder authority(String authority) { this.authority = authority; return this; }
        public Builder appendPath(String path) { this.path += "/" + path; return this; }
        public Builder appendQueryParameter(String key, String value) { queryParams.put(key, value); return this; }

        public Uri build() {
            StringBuilder sb = new StringBuilder();
            if (scheme != null) sb.append(scheme).append("://");
            if (authority != null) sb.append(authority);
            sb.append(path);
            if (!queryParams.isEmpty()) {
                sb.append("?");
                boolean first = true;
                for (Map.Entry<String, String> e : queryParams.entrySet()) {
                    if (!first) sb.append("&");
                    try {
                        sb.append(URLEncoder.encode(e.getKey(), "UTF-8"))
                          .append("=")
                          .append(URLEncoder.encode(e.getValue(), "UTF-8"));
                    } catch (Exception ex) {
                        sb.append(e.getKey()).append("=").append(e.getValue());
                    }
                    first = false;
                }
            }
            return Uri.parse(sb.toString());
        }
    }
}
