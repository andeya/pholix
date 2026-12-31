"""requests.adapters 垫片：插件只导入 HTTPAdapter 做类型/配置，实际请求在 requests 垫片里。"""


class BaseAdapter:
    def __init__(self):
        self.max_retries = 0

    def send(self, request, **kwargs):
        raise NotImplementedError("requests.adapters 垫片只提供导入面")

    def close(self):
        return None


class HTTPAdapter(BaseAdapter):
    def __init__(self, max_retries=0, pool_connections=10, pool_maxsize=10, **kwargs):
        super().__init__()
        self.max_retries = max_retries
        self.pool_connections = pool_connections
        self.pool_maxsize = pool_maxsize

    def init_poolmanager(self, *args, **kwargs):
        return None

    def proxy_manager_for(self, *args, **kwargs):
        return None
