"""base.spider 垫片：`base/spider.py` 的 Spider 基类。

依赖 Android/Java 桥的 `getActivity`/`proxyUrl`/`danmakuUrl` 不提供（见平台矩阵）。
"""

import json

import pholix_host


class Spider:
    def __init__(self):
        self.extend = ""

    def init(self, extend=""):
        pass

    def homeContent(self, filter):
        return {"class": []}

    def homeVideoContent(self):
        return {"list": []}

    def categoryContent(self, tid, pg, filter, extend):
        return {"list": []}

    def detailContent(self, ids):
        return {"list": []}

    def searchContent(self, key, quick, pg="1"):
        return {"list": []}

    def playerContent(self, flag, id, vipFlags):
        return {}

    def liveContent(self, url):
        return ""

    def proxy(self, params):
        return [404, "text/plain", ""]

    def isVideoFormat(self, url):
        return False

    def manualVideoCheck(self):
        return False

    def action(self, action):
        return {}

    def danmaku(self, id, emit):
        raise NotImplementedError("Spider does not support live danmaku")

    def destroy(self):
        pass

    def getDependence(self):
        return []

    def loadModule(self, name):
        return pholix_host.py_load_module(name)

    def loadSpider(self, name):
        spider = pholix_host.py_load_spider(name)
        for attribute in ("net", "local", "js", "dialog"):
            if hasattr(self, attribute):
                setattr(spider, attribute, getattr(self, attribute))
        return spider

    def log(self, msg):
        if isinstance(msg, (dict, list)):
            pholix_host.log(json.dumps(msg, ensure_ascii=False))
        else:
            pholix_host.log(str(msg))

    @staticmethod
    def link(name, target):
        if not isinstance(target, dict):
            raise TypeError("link requires a target dict")
        text = json.dumps(target, ensure_ascii=False, separators=(",", ":"), allow_nan=False)
        return "[a=cr:" + text + "/]" + str(name) + "[/a]"

    @staticmethod
    def page(items, pg, limit, total=None):
        pg = max(1, int(pg))
        if isinstance(limit, bool) or not isinstance(limit, int) or limit < 1:
            raise ValueError("page requires a positive limit")
        if total is None:
            total = len(items)
            items = items[(pg - 1) * limit : pg * limit]
        if isinstance(total, bool) or not isinstance(total, int) or total < 0:
            raise ValueError("page requires a nonnegative total")
        return {
            "list": items,
            "page": pg,
            "pagecount": max(1, (total + limit - 1) // limit),
            "limit": limit,
            "total": total,
        }
