"""runtime.net 垫片：`runtime/net.py` 的 NetAdapter / LocalAdapter / JsAdapter。

请求走 `pholix_host.net_request`（Rust 侧按 NetOptions 规则解析）；
缓存、Cookie 与本地键值表在进程内维护。流式、WebSocket、下载与 JS 求值需要平台桥，
显式抛 RuntimeError，不静默返回空值。
"""

import base64
import json
import time

import pholix_host

_CACHE = {}
_LOCAL = {}


def _invalid_constant(value):
    raise ValueError("Invalid JSON constant: " + value)


def _milliseconds(value, name):
    if isinstance(value, bool) or not isinstance(value, int):
        raise TypeError("%s requires integer milliseconds" % name)
    if value < 0 or value > 9223372036854775807:
        raise ValueError("%s milliseconds must be between 0 and Long.MAX_VALUE" % name)
    return value


def _cache_options(options, name):
    _milliseconds(options.get("ttl"), name)
    for flag in ("stale", "persist"):
        if flag in options and not isinstance(options[flag], bool):
            raise TypeError("%s %s requires a boolean" % (name, flag))


class JsAdapter:
    def __init__(self, native=None):
        self._native = native

    def eval(self, source, options=None):
        if not isinstance(source, str) or (options is not None and not isinstance(options, dict)):
            raise TypeError("Script requires source and an options dict")
        raise RuntimeError("Script bridge is unavailable")


class NetAdapter:
    def __init__(self, user_agent=None):
        self._user_agent = user_agent

    def session(self):
        return NetAdapter(self._user_agent)

    def getUserAgent(self):
        return pholix_host.net_user_agent()

    def sleep(self, ms):
        time.sleep(_milliseconds(ms, "sleep") / 1000.0)

    def getCookie(self, url):
        if not isinstance(url, str):
            raise TypeError("getCookie requires a URL string")
        return pholix_host.cookie_get(url)

    def setCookie(self, url, cookie):
        if not isinstance(url, str) or not isinstance(cookie, str):
            raise TypeError("setCookie requires URL and cookie strings")
        return pholix_host.cookie_set(url, cookie)

    def req(self, url, options=None):
        if not isinstance(url, str) or (options is not None and not isinstance(options, dict)):
            raise TypeError("req requires a URL string and an options dict")
        options = {} if options is None else dict(options)
        if "data" in options and "postType" not in options:
            options["postType"] = "json"
        settings = json.dumps(options, ensure_ascii=False, allow_nan=False)
        reply = json.loads(pholix_host.net_request(url, settings))
        error = reply.get("error") or ""
        if error:
            return {"code": "", "headers": {}, "content": "", "error": error}
        content = reply.get("content", "")
        buffer = reply.get("buffer", 0)
        if buffer == 1:
            content = list(base64.b64decode(content))
        elif buffer == 3:
            content = base64.b64decode(content)
        return {
            "code": reply.get("code"),
            "headers": reply.get("headers") or {},
            "content": content,
        }

    def json(self, url, options=None):
        result = self.req(url, options)
        if result.get("error"):
            raise RuntimeError(result["error"])
        code = result.get("code")
        if not isinstance(code, int) or code < 200 or code >= 300:
            raise RuntimeError("HTTP " + str(code))
        content = result.get("content")
        if not isinstance(content, str):
            raise RuntimeError("JSON requests require text content")
        return json.loads(content, parse_constant=_invalid_constant)

    def cachedText(self, key, options, loader):
        if not isinstance(key, str) or not key:
            raise ValueError("cached requires a nonempty string key")
        if not isinstance(options, dict):
            raise TypeError("cached requires an options dict")
        _cache_options(options, "cached")
        if not callable(loader):
            raise TypeError("cached requires a callable loader")
        entry = _CACHE.get(key)
        now = int(time.time() * 1000)
        if entry is not None and (now < entry[0] or options.get("stale")):
            return entry[1]
        text = json.dumps(loader(), ensure_ascii=False, separators=(",", ":"), allow_nan=False)
        _CACHE[key] = (now + options.get("ttl", 0), text)
        return text

    def cached(self, key, options, loader):
        return json.loads(self.cachedText(key, options, loader))

    def refresh(self, key, options, loader):
        if (
            not isinstance(key, str)
            or not key
            or not isinstance(options, dict)
            or not callable(loader)
        ):
            raise ValueError("refresh requires a key, options and callable loader")
        _cache_options(options, "refresh")
        text = json.dumps(loader(), ensure_ascii=False, separators=(",", ":"), allow_nan=False)
        _CACHE[key] = (int(time.time() * 1000) + options.get("ttl", 0), text)

    def peek(self, key):
        entry = _CACHE.get(key)
        return None if entry is None else json.loads(entry[1])

    def clearCache(self, key=None):
        if key is None:
            _CACHE.clear()
        else:
            _CACHE.pop(key, None)

    def batch(self, requests, limit=4):
        if (
            not isinstance(requests, list)
            or isinstance(limit, bool)
            or not isinstance(limit, int)
            or limit < 1
        ):
            raise ValueError("batch requires a request list and positive limit")
        results = []
        for item in requests:
            if (
                not isinstance(item, dict)
                or not isinstance(item.get("url"), str)
                or (item.get("options") is not None and not isinstance(item["options"], dict))
            ):
                raise ValueError("Invalid batch request")
            results.append(self.req(item["url"], item.get("options")))
        return results

    def map(self, items, mapper, limit=4):
        if (
            not isinstance(items, list)
            or not callable(mapper)
            or type(limit) is not int
            or not 1 <= limit <= 2147483647
        ):
            raise ValueError("map requires a list, callable mapper and positive limit")
        return [mapper(item, index) for index, item in enumerate(items)]

    def openStream(self, url, options=None):
        raise RuntimeError("openStream is not supported in the pholix Python runtime")

    def stream(self, source, options=None):
        raise RuntimeError("stream is not supported in the pholix Python runtime")

    def download(self, url, path, options=None):
        raise RuntimeError("download is not supported in the pholix Python runtime")

    def ws(self, url, options=None):
        raise RuntimeError("ws is not supported in the pholix Python runtime")

    def connect(self, url, options, callback):
        raise RuntimeError("connect is not supported in the pholix Python runtime")

    def close(self):
        pass

    def __enter__(self):
        return self

    def __exit__(self, exc_type, exc_value, traceback):
        return False


class LocalAdapter:
    def get(self, key, default=None):
        value = _LOCAL.get(key)
        return default if value is None else json.loads(value)

    def set(self, key, value):
        _LOCAL[key] = json.dumps(
            value, ensure_ascii=False, separators=(",", ":"), allow_nan=False
        )

    def delete(self, key):
        _LOCAL.pop(key, None)
