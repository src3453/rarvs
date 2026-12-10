package dev.rarvs.camera

import android.annotation.SuppressLint
import android.content.Context
import android.webkit.JavascriptInterface
import android.webkit.WebView

/**
 * The parameter drawer (mobile/drawer). It reads the settings from
 * SharedPreferences and hands every change to [onSave], on the WebView's thread.
 */
@SuppressLint("SetJavaScriptEnabled", "ViewConstructor") // only the bundled page is loaded
class SettingsDrawer(context: Context, private val onSave: (String) -> Unit) : WebView(context) {
    private inner class Bridge {
        @JavascriptInterface
        fun defaults(): String = Native.defaultParams()

        @JavascriptInterface
        fun load(): String =
            context.getSharedPreferences("settings", Context.MODE_PRIVATE).getString("params", "") ?: ""

        @JavascriptInterface
        fun save(json: String) = onSave(json)
    }

    init {
        settings.javaScriptEnabled = true
        addJavascriptInterface(Bridge(), "Rarvs")
        loadUrl("file:///android_asset/drawer/index.html")
    }

    /** Take over settings changed outside the drawer. */
    fun reloadSettings() = evaluateJavascript("window.reload && window.reload()", null)
}
