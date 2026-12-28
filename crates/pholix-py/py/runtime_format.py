"""runtime.format 垫片：用 yapf 重排源码；pholix 只做语法校验并原样返回。"""

import ast


def format_source(source):
    ast.parse(source, filename="spider.py")
    return source
