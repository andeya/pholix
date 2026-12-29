"""runtime.dialog 垫片：`runtime/dialog.py` 的 DialogAdapter。

Python 插件运行在工作线程，没有同步的宿主对话框桥；调用时显式报错。
"""


class DialogAdapter:
    def __call__(self, options, callback=None):
        if not isinstance(options, dict):
            raise TypeError("Dialog options must be a dict")
        if callback is not None and not callable(callback):
            raise TypeError("Dialog callback must be callable")
        raise RuntimeError("dialog is not available in the pholix Python runtime")

    def close(self):
        pass
