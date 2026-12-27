package dev.pholix.app

import android.webkit.JavascriptInterface

/** 页面脚本 `window.ipc.postMessage(...)` 的桥；wry 以 `ipc` 为名注册到 WebView。 */
class Ipc(private val webViewClient: RustWebViewClient) {
    @JavascriptInterface
    fun postMessage(message: String?) {
        if (message != null) {
            ipc(webViewClient.currentUrl, message)
        }
    }

    private external fun ipc(url: String, message: String)
}
