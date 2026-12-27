package dev.pholix.app

import android.os.Bundle
import android.view.View
import android.view.ViewGroup
import android.widget.FrameLayout
import dev.rune.RuneActivity

/**
 * Pholix 的 Android 入口：在 Rune 的 [RuneActivity] 之上加一层覆盖容器。
 *
 * wry 创建 WebView 后会调用 `activity.setContentView(webview)`；这里拦下这种调用，
 * 把 [RustWebView] 叠到 Rune 视图上方，而不是替换掉 `RuneView`。覆盖层默认隐藏，
 * 由 Rust 侧在加载页面时显示、关闭会话时销毁。
 */
class PholixActivity : RuneActivity(), WryActivity {
    private var overlayRoot: FrameLayout? = null
    private var overlayView: RustWebView? = null

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        current = this
    }

    override fun onDestroy() {
        if (current === this) {
            current = null
        }
        super.onDestroy()
    }

    override fun setContentView(view: View?) {
        if (view is RustWebView) {
            attachWebView(view)
            return
        }
        val container = FrameLayout(this)
        overlayRoot = container
        if (view != null) {
            container.addView(
                view,
                FrameLayout.LayoutParams(
                    ViewGroup.LayoutParams.MATCH_PARENT,
                    ViewGroup.LayoutParams.MATCH_PARENT,
                ),
            )
        }
        super.setContentView(container)
    }

    private fun attachWebView(webView: RustWebView) {
        val container = overlayRoot
        if (container == null) {
            super.setContentView(webView)
            return
        }
        val previous = overlayView
        if (previous != null && previous !== webView) {
            (previous.parent as? ViewGroup)?.removeView(previous)
        }
        overlayView = webView
        container.addView(
            webView,
            FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.MATCH_PARENT,
            ),
        )
        webView.visibility = View.GONE
    }

    /** wry 的 JNI 通过这个方法按类名找宿主类（RustWebView / Ipc / ...）。 */
    fun getAppClass(name: String): Class<*> = Class.forName(name, true, classLoader)

    /** wry 创建 WebView 后的回调；真正的挂载在 [setContentView] 里完成。 */
    fun setWebView(webView: RustWebView) {
        overlayView = webView
    }

    companion object {
        /** 当前 Activity；Rust 侧通过 JNI 读取它初始化 wry 的 Android 通道。 */
        @JvmField
        var current: PholixActivity? = null
    }
}
