"""BeautifulSoup 的 Rust 后端垫片：DOM/CSS 由 pholix_shim 完成。"""

import json
import pholix_shim


def _encode_attrs(attrs, kwargs):
    result = {}
    if attrs:
        for key, value in attrs.items():
            result["class" if key == "class_" else key] = value
    for key, value in kwargs.items():
        if key in ("recursive", "limit", "text", "string"):
            continue
        result["class" if key == "class_" else key] = value
    clean = {}
    for key, value in result.items():
        if value is None:
            continue
        if isinstance(value, (list, tuple)):
            if len(value) == 1:
                clean[key] = str(value[0])
            else:
                clean[key] = str(value[0]) if value else True
        elif isinstance(value, bool):
            clean[key] = value
        else:
            clean[key] = str(value)
    return clean


def _parse_nodes(raw):
    return [Tag(item) for item in json.loads(raw)]


def _find_all(html, name, attrs=None, kwargs=None):
    kwargs = kwargs or {}
    names = []
    if name is None or name is True:
        names = [""]
    elif isinstance(name, (list, tuple)):
        names = [str(item) for item in name]
    else:
        names = [str(name)]
    encoded = json.dumps(_encode_attrs(attrs, kwargs))
    found = []
    for tag in names:
        found.extend(_parse_nodes(pholix_shim.html_find_all(str(html), tag, encoded)))
    text_filter = kwargs.get("string")
    if text_filter is None:
        text_filter = kwargs.get("text")
    if text_filter is not None:
        if callable(text_filter):
            found = [node for node in found if text_filter(node.text)]
        else:
            needle = str(text_filter)
            found = [node for node in found if needle in node.text]
    limit = kwargs.get("limit")
    if limit is not None:
        found = found[:int(limit)]
    return found


def _select(html, selector):
    return _parse_nodes(pholix_shim.html_select(str(html), str(selector)))


class Tag:
    def __init__(self, data):
        self._data = data
        self.name = data.get("tag", "")
        self.attrs = dict(data.get("attrs") or {})
        classes = self.attrs.get("class")
        if isinstance(classes, str):
            self.attrs["class"] = classes.split()

    @property
    def text(self):
        return self._data.get("text", "")

    @property
    def string(self):
        return self._data.get("text", "")

    def get(self, key, default=None):
        if key == "class_":
            key = "class"
        return self.attrs.get(key, default)

    def __getitem__(self, key):
        if key == "class_":
            key = "class"
        return self.attrs[key]

    def __contains__(self, key):
        return self.get(key) is not None

    def has_attr(self, key):
        return self.get(key) is not None

    def get_text(self, separator="", strip=False):
        text = self._data.get("text", "")
        return text.strip() if strip else text

    def find_all(self, name=None, attrs=None, **kwargs):
        return _find_all(self._data.get("html", ""), name, attrs, kwargs)

    def find(self, name=None, attrs=None, **kwargs):
        found = self.find_all(name, attrs, **kwargs)
        return found[0] if found else None

    def select(self, selector):
        return _select(self._data.get("html", ""), selector)

    def select_one(self, selector):
        found = self.select(selector)
        return found[0] if found else None

    def __str__(self):
        return self._data.get("html", "")

    def __repr__(self):
        return self._data.get("html", "")


class BeautifulSoup:
    def __init__(self, markup="", features="html.parser", **kwargs):
        if isinstance(markup, (bytes, bytearray)):
            markup = bytes(markup).decode("utf-8", "replace")
        self._html = str(markup or "")

    def find_all(self, name=None, attrs=None, **kwargs):
        return _find_all(self._html, name, attrs, kwargs)

    def find(self, name=None, attrs=None, **kwargs):
        found = self.find_all(name, attrs, **kwargs)
        return found[0] if found else None

    def select(self, selector):
        return _select(self._html, selector)

    def select_one(self, selector):
        found = self.select(selector)
        return found[0] if found else None

    def get_text(self, separator="", strip=False):
        bodies = _select(self._html, "body")
        if bodies:
            text = bodies[0].text
        else:
            text = _find_all(self._html, None, None, {})
            text = "".join(node.text for node in text)
        return text.strip() if strip else text

    @property
    def text(self):
        return self.get_text()

    def prettify(self):
        return self._html

    def __str__(self):
        return self._html

    def __repr__(self):
        return self._html
