"""requests 的 RustPython 垫片：HTTP 在 pholix_shim.http_request 中执行。"""

import base64
import json
import pholix_shim

from requests.exceptions import HTTPError, RequestException


def _quote(value):
    text = str(value)
    out = []
    for byte in text.encode("utf-8"):
        if byte == 32:
            out.append("+")
        elif (48 <= byte <= 57) or (65 <= byte <= 90) or (97 <= byte <= 122) or byte in (45, 46, 95, 126):
            out.append(chr(byte))
        else:
            out.append("%%%02X" % byte)
    return "".join(out)


def _urlencode(params):
    if not params:
        return ""
    if isinstance(params, dict):
        items = params.items()
    else:
        items = params
    out = []
    for key, value in items:
        if value is None:
            continue
        if isinstance(value, (list, tuple)):
            for item in value:
                out.append(_quote(key) + "=" + _quote(item))
        else:
            out.append(_quote(key) + "=" + _quote(value))
    return "&".join(out)


def _as_bytes(value):
    if isinstance(value, str):
        return value.encode("utf-8")
    return bytes(value)


def _as_text(value):
    if isinstance(value, (bytes, bytearray)):
        return bytes(value).decode("utf-8", "replace")
    return str(value)


class CaseInsensitiveDict(dict):
    def __init__(self, data=None):
        dict.__init__(self)
        self._lower = {}
        if data:
            for key, value in data.items():
                self[key] = value

    def __setitem__(self, key, value):
        dict.__setitem__(self, key, value)
        self._lower[str(key).lower()] = key

    def __getitem__(self, key):
        lower = str(key).lower()
        actual = self._lower.get(lower, key)
        return dict.__getitem__(self, actual)

    def get(self, key, default=None):
        try:
            return self[key]
        except KeyError:
            return default

    def __contains__(self, key):
        return str(key).lower() in self._lower

    def copy(self):
        return CaseInsensitiveDict(dict(self))


class Response:
    def __init__(self, reply):
        self.status_code = int(reply.get("status") or 0)
        self.url = reply.get("url") or ""
        self.headers = CaseInsensitiveDict(reply.get("headers") or {})
        self._content = base64.b64decode(reply.get("content") or "")
        self._text = reply.get("text") or ""
        self.encoding = "utf-8"
        self.reason = ""

    @property
    def ok(self):
        return 200 <= self.status_code < 400

    @property
    def content(self):
        return self._content

    @property
    def text(self):
        return self._text

    @property
    def apparent_encoding(self):
        return self.encoding

    def json(self):
        return json.loads(self._text)

    def raise_for_status(self):
        if self.status_code >= 400:
            raise HTTPError("HTTP %s" % self.status_code)

    def iter_content(self, chunk_size=1024, decode_unicode=False):
        size = chunk_size or 1024
        result = []
        for index in range(0, len(self._content), size):
            chunk = self._content[index:index + size]
            if decode_unicode:
                chunk = chunk.decode(self.encoding or "utf-8", "replace")
            result.append(chunk)
        return result

    def iter_lines(self, chunk_size=512, decode_unicode=False):
        text = self._text if decode_unicode else self._content
        return text.split(b"\n" if isinstance(text, bytes) else "\n")

    def close(self):
        pass

    def __enter__(self):
        return self

    def __exit__(self, *args):
        return False


class Session:
    def __init__(self):
        self.headers = CaseInsensitiveDict({"User-Agent": "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/136.0 Safari/537.36"})
        self.cookies = {}

    def _timeout_ms(self, timeout):
        if isinstance(timeout, (list, tuple)):
            values = [float(value) for value in timeout if value is not None]
            timeout = max(values) if values else 15
        if timeout is None:
            timeout = 15
        return int(float(timeout) * 1000)

    def request(self, method, url, **kwargs):
        url = str(url)
        params = kwargs.get("params")
        if params:
            url += ("&" if "?" in url else "?") + _urlencode(params)
        headers = self.headers.copy()
        extra = kwargs.get("headers")
        if extra:
            for key, value in extra.items():
                headers[key] = value
        cookies = dict(self.cookies)
        extra_cookies = kwargs.get("cookies")
        if extra_cookies:
            cookies.update(extra_cookies)
        if cookies and "Cookie" not in headers:
            headers["Cookie"] = "; ".join("%s=%s" % (key, value) for key, value in cookies.items())
        body = ""
        payload = kwargs.get("json")
        data = kwargs.get("data")
        if payload is not None:
            body = json.dumps(payload, ensure_ascii=False)
            if "Content-Type" not in headers:
                headers["Content-Type"] = "application/json"
        elif data is not None:
            if isinstance(data, (dict, list, tuple)):
                body = _urlencode(data)
                if "Content-Type" not in headers:
                    headers["Content-Type"] = "application/x-www-form-urlencoded"
            else:
                body = _as_text(data)
        reply = json.loads(pholix_shim.http_request(
            str(method).upper(), url, json.dumps(dict(headers)), body,
            self._timeout_ms(kwargs.get("timeout")),
        ))
        error = reply.get("error")
        if error:
            raise RequestException(str(error))
        response = Response(reply)
        cookie_header = response.headers.get("set-cookie")
        if cookie_header:
            for part in str(cookie_header).split(","):
                piece = part.split(";")[0].strip()
                if "=" in piece:
                    key, value = piece.split("=", 1)
                    self.cookies[key.strip()] = value.strip()
        return response

    def get(self, url, **kwargs):
        return self.request("GET", url, **kwargs)

    def post(self, url, **kwargs):
        return self.request("POST", url, **kwargs)

    def put(self, url, **kwargs):
        return self.request("PUT", url, **kwargs)

    def delete(self, url, **kwargs):
        return self.request("DELETE", url, **kwargs)

    def head(self, url, **kwargs):
        return self.request("HEAD", url, **kwargs)

    def close(self):
        pass


def request(method, url, **kwargs):
    return Session().request(method, url, **kwargs)


def get(url, params=None, **kwargs):
    if params is not None:
        kwargs["params"] = params
    return Session().request("GET", url, **kwargs)


def post(url, data=None, json_data=None, **kwargs):
    if data is not None:
        kwargs["data"] = data
    if json_data is not None:
        kwargs["json"] = json_data
    return Session().request("POST", url, **kwargs)


def put(url, data=None, **kwargs):
    if data is not None:
        kwargs["data"] = data
    return Session().request("PUT", url, **kwargs)


def delete(url, **kwargs):
    return Session().request("DELETE", url, **kwargs)


def head(url, **kwargs):
    return Session().request("HEAD", url, **kwargs)


def session():
    return Session()
