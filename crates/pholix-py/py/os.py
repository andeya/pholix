"""os 垫片：RustPython 没有 posix 原生模块；提供插件常用面（路径/随机/环境）。"""

import base64

import pholix_shim
import os.path as path

sep = "/"
altsep = None
pathsep = ":"
linesep = "\n"
name = "posix"
curdir = "."
pardir = ".."
defpath = ":"
environ = {}


def getenv(key, default=None):
    return environ.get(key, default)


def getpid():
    return 1


def getuid():
    return 0


def cpu_count():
    return 1


def getcwd():
    return "/"


def urandom(n):
    return base64.b64decode(pholix_shim.random_bytes(int(n)))


def makedirs(path, mode=0o777, exist_ok=False):
    return None


def mkdir(path, mode=0o777):
    return None


def remove(path):
    return None


def unlink(path):
    return None


def rename(source, destination):
    return None


def listdir(path="."):
    return []


def exists(path):
    return False


def isfile(path):
    return False


def isdir(path):
    return False


def getsize(path):
    return 0


def walk(top, topdown=True, onerror=None, followlinks=False):
    return iter(())


def system(command):
    return 1


def popen(command, mode="r", buffering=-1):
    raise OSError("os.popen 未实现")
