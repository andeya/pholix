"""os.path 垫片：RustPython 没有 posix 模块，插件常用路径运算在纯 Python 里补齐。"""

sep = "/"
altsep = None
extsep = "."
pathsep = ":"
curdir = "."
pardir = ".."
defpath = ":"


def join(a, *p):
    parts = [str(a)]
    for item in p:
        item = str(item)
        if item.startswith("/"):
            parts = [item]
        elif parts and parts[-1].endswith("/"):
            parts.append(item)
        else:
            parts.append("/" + item)
    return "".join(parts)


def splitdrive(path):
    return ("", str(path))


def split(path):
    p = str(path)
    index = p.rfind("/") + 1
    return (p[:index], p[index:])


def splitext(path):
    p = str(path)
    dot = p.rfind(".")
    slash = p.rfind("/")
    if dot > slash and dot >= 0 and p[dot:] not in (".", ".."):
        return (p[:dot], p[dot:])
    return (p, "")


def basename(path):
    return split(path)[1].rstrip("/") or ""


def dirname(path):
    p = str(path)
    index = p.rfind("/") + 1
    return p[:index].rstrip("/") or "/"


def isabs(path):
    return str(path).startswith("/")


def normpath(path):
    p = str(path)
    if not p:
        return "."
    absolute = p.startswith("/")
    parts = []
    for part in p.split("/"):
        if part == "" or part == ".":
            continue
        if part == "..":
            if parts and parts[-1] != "..":
                parts.pop()
            elif not absolute:
                parts.append("..")
        else:
            parts.append(part)
    result = "/".join(parts)
    if absolute:
        result = "/" + result
    return result or ("/" if absolute else ".")


def abspath(path):
    p = str(path)
    return normpath(p) if p.startswith("/") else normpath("/" + p)


def realpath(path):
    return abspath(path)


def normcase(path):
    return str(path)


def expanduser(path):
    p = str(path)
    if p.startswith("~"):
        rest = p[1:]
        return "/" + rest.lstrip("/") if rest else "/"
    return p


def commonprefix(items):
    items = [str(item) for item in items]
    if not items:
        return ""
    prefix = items[0]
    for item in items[1:]:
        while not item.startswith(prefix):
            prefix = prefix[:-1]
            if not prefix:
                return ""
    return prefix


def exists(path):
    return False


def isfile(path):
    return False


def isdir(path):
    return False


def getsize(path):
    return 0


def getmtime(path):
    return 0.0


def samefile(a, b):
    return str(a) == str(b)
