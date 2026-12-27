"""pyquery 的轻量垫片：对象模型复用 bs4 垫片与 pholix_shim 选择器。"""

from bs4 import BeautifulSoup, Tag, _find_all, _select


class PyQuery:
    def __init__(self, source=None, context=None):
        self._elements = []
        self._soup = None
        self._html = ""
        if source is None:
            return
        if isinstance(source, BeautifulSoup):
            self._soup = source
            self._html = source._html
        elif isinstance(source, Tag):
            self._elements = [source]
            self._html = source._data.get("html", "")
        elif isinstance(source, (list, tuple)):
            self._elements = list(source)
            if self._elements:
                self._html = self._elements[0]._data.get("html", "")
        else:
            text = str(source)
            if context is not None and not text.lstrip().startswith("<"):
                base = PyQuery(context)
                selected = base(text)
                self._elements = selected._elements
                self._html = selected._html
            else:
                self._soup = BeautifulSoup(text)
                self._html = text

    @property
    def length(self):
        if self._elements:
            return len(self._elements)
        return 1 if self._soup is not None else 0

    def __len__(self):
        return self.length

    def __bool__(self):
        return self.length > 0

    def __call__(self, selector, context=None):
        if context is not None:
            return PyQuery(selector, context)
        if self._soup is not None:
            return PyQuery(self._soup.select(selector))
        results = []
        for element in self._elements:
            results.extend(element.select(selector))
        return PyQuery(results)

    def find(self, selector):
        results = []
        for element in self._elements:
            results.extend(element.select(selector))
        if not self._elements and self._soup is not None:
            return PyQuery(self._soup.select(selector))
        return PyQuery(results)

    def eq(self, index):
        try:
            return PyQuery([self._elements[int(index)]])
        except IndexError:
            return PyQuery([])

    def __getitem__(self, index):
        if isinstance(index, slice):
            return PyQuery(self._elements[index])
        return self.eq(index)

    def items(self):
        return [PyQuery([element]) for element in self._elements]

    def each(self, callback):
        for index, element in enumerate(self._elements):
            if callback(index, PyQuery([element])) is False:
                break
        return self

    def attr(self, name, value=None):
        if not self._elements:
            return None
        if value is None:
            raw = self._elements[0]._data.get("attrs") or {}
            return raw.get(name)
        for element in self._elements:
            element.attrs[name] = value
            raw = element._data.setdefault("attrs", {})
            raw[name] = value
        return self

    def remove_attr(self, name):
        for element in self._elements:
            if name in element.attrs:
                del element.attrs[name]
        return self

    def text(self, value=None):
        if value is not None:
            return self
        return "".join(element.text for element in self._elements)

    def html(self, value=None):
        if value is not None:
            return self
        if self._elements:
            return self._elements[0]._data.get("html", "")
        return self._html

    def val(self, value=None):
        if value is None:
            return self.attr("value")
        return self.attr("value", value)

    def __iter__(self):
        return iter(self.items())

    def __str__(self):
        return self.html()

    def __repr__(self):
        return self.html()
