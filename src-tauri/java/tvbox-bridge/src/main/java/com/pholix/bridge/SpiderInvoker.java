package com.pholix.bridge;

import com.github.catvod.crawler.Spider;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.HashMap;
import java.util.List;
import java.util.concurrent.ConcurrentHashMap;
import org.json.JSONObject;

/**
 * Wraps all Spider method calls so Rust only needs to pass a sourceId string.
 * Spiders are registered in a Java-side map, eliminating JNI GlobalRef cloning
 * which is fragile and prone to "creating global ref" errors.
 */
public class SpiderInvoker {

    private static final ConcurrentHashMap<String, Spider> registry = new ConcurrentHashMap<>();

    public static void register(String sourceId, Spider spider) {
        registry.put(sourceId, spider);
    }

    public static void unregister(String sourceId) {
        Spider removed = registry.remove(sourceId);
        if (removed != null) {
            try { removed.destroy(); } catch (Throwable ignored) {}
        }
    }

    private static Spider get(String sourceId) {
        Spider s = registry.get(sourceId);
        if (s == null) throw new IllegalStateException("No spider registered for: " + sourceId);
        return s;
    }

    public static String callHome(String sourceId, String filterStr) {
        try {
            Spider spider = get(sourceId);
            boolean filter = !"false".equalsIgnoreCase(filterStr) && !"0".equals(filterStr);
            String result = spider.homeContent(filter);
            return result != null ? result : "{}";
        } catch (Throwable t) {
            return errorJson("callHome", t);
        }
    }

    public static String callCategory(String sourceId, String tid, String pg,
                                       String filterStr, String extendJson) {
        try {
            Spider spider = get(sourceId);
            boolean filter = !"false".equalsIgnoreCase(filterStr) && !"0".equals(filterStr);
            HashMap<String, String> extend = new HashMap<>();
            if (extendJson != null && !extendJson.isEmpty() && !extendJson.equals("{}")) {
                try {
                    JSONObject obj = new JSONObject(extendJson);
                    for (String key : obj.keySet()) {
                        extend.put(key, obj.optString(key, ""));
                    }
                } catch (Exception ignored) {}
            }
            String result = spider.categoryContent(tid, pg, filter, extend);
            return result != null ? result : "{\"list\":[]}";
        } catch (Throwable t) {
            return errorJson("callCategory", t);
        }
    }

    public static String callDetail(String sourceId, String ids) {
        try {
            Spider spider = get(sourceId);
            List<String> idList;
            if (ids.contains(",")) {
                idList = Arrays.asList(ids.split(","));
            } else {
                idList = new ArrayList<>();
                idList.add(ids);
            }
            String result = spider.detailContent(idList);
            return result != null ? result : "{\"list\":[]}";
        } catch (Throwable t) {
            return errorJson("callDetail", t);
        }
    }

    public static String callSearch(String sourceId, String keyword, String quickStr, String pg) {
        try {
            Spider spider = get(sourceId);
            boolean quick = "true".equalsIgnoreCase(quickStr) || "1".equals(quickStr);
            String result = spider.searchContent(keyword, quick, pg);
            return result != null ? result : "{\"list\":[]}";
        } catch (Throwable t) {
            return errorJson("callSearch", t);
        }
    }

    public static String callPlayer(String sourceId, String flag, String id, String vipFlagsStr) {
        try {
            Spider spider = get(sourceId);
            List<String> vipFlags = new ArrayList<>();
            if (vipFlagsStr != null && !vipFlagsStr.isEmpty()) {
                vipFlags.addAll(Arrays.asList(vipFlagsStr.split(",")));
            }
            String result = spider.playerContent(flag, id, vipFlags);
            return result != null ? result : "{}";
        } catch (Throwable t) {
            return errorJson("callPlayer", t);
        }
    }

    private static String errorJson(String method, Throwable t) {
        System.err.println("[SpiderInvoker] " + method + " failed: " + t);
        t.printStackTrace();
        String msg = t.getMessage();
        if (msg == null) msg = t.getClass().getName();
        return "{\"__error\":\"" + msg.replace("\\", "\\\\").replace("\"", "\\\"") + "\"}";
    }
}
