package dev.pholix.app

import android.annotation.SuppressLint
import android.content.Context
import android.view.View
import android.view.ViewGroup
import android.webkit.CookieManager
import android.webkit.WebView
import android.widget.FrameLayout

/** wry 的 Android WebView：类名、构造函数与方法签名与 wry 的 JNI 调用一一对应。 */
@SuppressLint("SetJavaScriptEnabled")
class RustWebView(
    context: Context,
    val initScripts: Array<String>,
    val id: String,
) : WebView(context) {
    init {
        settings.javaScriptEnabled = true
        settings.domStorageEnabled = true
        settings.mediaPlaybackRequiresUserGesture = false
        settings.javaScriptCanOpenWindowsAutomatically = true
        settings.loadWithOverviewMode = true
        settings.useWideViewPort = true
        CookieManager.getInstance().setAcceptCookie(true)
        CookieManager.getInstance().setAcceptThirdPartyCookies(this, true)
    }

    fun loadUrlMainThread(url: String) {
        post { loadUrl(url) }
    }

    fun loadUrlMainThread(url: String, additionalHttpHeaders: Map<String, String>) {
        post { loadUrl(url, additionalHttpHeaders) }
    }

    override fun loadUrl(url: String) {
        if (!shouldOverride(url)) {
            super.loadUrl(url)
        }
    }

    override fun loadUrl(url: String, additionalHttpHeaders: Map<String, String>) {
        if (!shouldOverride(url)) {
            super.loadUrl(url, additionalHttpHeaders)
        }
    }

    fun loadHTMLMainThread(html: String) {
        post { loadData(html, "text/html", "utf-8") }
    }

    fun evalScript(id: Int, script: String) {
        post {
            evaluateJavascript(script) { result -> onEval(id, result ?: "null") }
        }
    }

    fun getCookies(url: String): String = CookieManager.getInstance().getCookie(url) ?: ""

    fun clearAllBrowsingData() {
        CookieManager.getInstance().removeAllCookies(null)
        clearCache(true)
        clearHistory()
        clearFormData()
    }

    /** 显示或隐藏覆盖层；Rust 在页面开始加载后显示，关闭会话时隐藏并销毁。 */
    fun setOverlayVisible(visible: Boolean) {
        visibility = if (visible) View.VISIBLE else View.GONE
    }

    /** 设置覆盖层相对窗口的留白（dp），与 Rust 的 OverlayInsets 对应。 */
    fun setOverlayInsetsDp(left: Float, top: Float, right: Float, bottom: Float) {
        val density = resources.displayMetrics.density
        val params = layoutParams as? FrameLayout.LayoutParams ?: return
        params.leftMargin = (left * density).toInt()
        params.topMargin = (top * density).toInt()
        params.rightMargin = (right * density).toInt()
        params.bottomMargin = (bottom * density).toInt()
        layoutParams = params
    }

    /** 停止加载并从覆盖层移除自身；下一次会话会创建新的 WebView。 */
    fun destroyOverlay() {
        stopLoading()
        visibility = View.GONE
        (parent as? ViewGroup)?.removeView(this)
        destroy()
    }

    private external fun shouldOverride(url: String): Boolean
    private external fun onEval(id: Int, result: String)
}
