package dev.rarvs.camera

import android.Manifest
import android.annotation.SuppressLint
import android.app.AlertDialog
import android.content.ContentUris
import android.content.Intent
import android.content.pm.PackageManager
import android.graphics.Bitmap
import android.graphics.Color
import android.graphics.Typeface
import android.hardware.Sensor
import android.hardware.SensorEvent
import android.hardware.SensorEventListener
import android.hardware.SensorManager
import android.util.Log
import android.os.Bundle
import android.provider.MediaStore
import android.view.Gravity
import android.view.View
import android.view.ViewGroup.LayoutParams.MATCH_PARENT
import android.view.ViewGroup.LayoutParams.WRAP_CONTENT
import android.view.inputmethod.EditorInfo
import android.view.WindowManager
import android.webkit.JavascriptInterface
import android.webkit.WebView
import android.widget.Button
import android.widget.CheckBox
import android.widget.EditText
import android.widget.FrameLayout
import android.widget.LinearLayout
import android.widget.TextView
import android.widget.Toast
import androidx.activity.ComponentActivity
import androidx.activity.addCallback
import androidx.activity.result.contract.ActivityResultContracts
import androidx.camera.core.Camera
import androidx.camera.core.CameraSelector
import androidx.camera.core.ImageAnalysis
import androidx.camera.core.ImageProxy
import androidx.camera.core.resolutionselector.ResolutionSelector
import androidx.camera.core.resolutionselector.ResolutionStrategy
import androidx.camera.lifecycle.ProcessCameraProvider
import org.json.JSONObject
import java.nio.ByteBuffer
import java.text.SimpleDateFormat
import java.util.Date
import java.util.Locale
import java.util.concurrent.Executors
import kotlin.math.sqrt

/**
 * The native session and the recorder are only used on [worker] (except
 * [Native.processAudio], which the recorder calls from its audio thread and
 * which the Rust side serializes).
 */
class MainActivity : ComponentActivity(), SensorEventListener {
    private val worker = Executors.newSingleThreadExecutor()
    private var handle = 0L
    private var output: ByteBuffer? = null
    private var recorder: Recorder? = null
    private var camera: Camera? = null
    private var front = false

    private val profiler = Profiler()

    @Volatile
    private var showStats = false

    /** Largest disturbance since the last camera frame. */
    @Volatile
    private var disturbance = 0f

    private lateinit var picture: VhsView
    private lateinit var drawer: WebView
    private lateinit var recButton: Button
    private lateinit var statsView: TextView

    private val prefs by lazy { getSharedPreferences("settings", MODE_PRIVATE) }

    private val permissions =
        registerForActivityResult(ActivityResultContracts.RequestMultiplePermissions()) { startCamera() }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        window.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
        val params = prefs.getString("params", null) ?: Native.defaultParams()
        worker.execute { handle = Native.create(params) }
        buildUi()
        onBackPressedDispatcher.addCallback(this) {
            if (drawer.visibility == View.VISIBLE) drawer.visibility = View.GONE else finish()
        }
        if (granted(Manifest.permission.CAMERA) && granted(Manifest.permission.RECORD_AUDIO)) {
            startCamera()
        } else {
            permissions.launch(arrayOf(Manifest.permission.CAMERA, Manifest.permission.RECORD_AUDIO))
        }
    }

    private fun granted(permission: String) =
        checkSelfPermission(permission) == PackageManager.PERMISSION_GRANTED

    private fun dp(value: Int) = (value * resources.displayMetrics.density).toInt()

    @SuppressLint("SetJavaScriptEnabled") // only the bundled drawer page is loaded
    private fun buildUi() {
        picture = VhsView(this) { disturb(it) }
        val root = FrameLayout(this).apply { setBackgroundColor(Color.BLACK) }
        root.addView(picture, FrameLayout.LayoutParams(MATCH_PARENT, MATCH_PARENT))

        fun column(side: Int, vararg buttons: Button) {
            val column = LinearLayout(this).apply {
                orientation = LinearLayout.VERTICAL
                gravity = Gravity.CENTER
                buttons.forEach { addView(it, LinearLayout.LayoutParams(dp(96), 0, 1f)) }
            }
            root.addView(column, FrameLayout.LayoutParams(WRAP_CONTENT, MATCH_PARENT, side))
        }
        recButton = button("REC") { toggleRecording() }
        column(
            Gravity.START,
            button("SELFIE") { front = !front; startCamera() },
            button("MENU") { toggleDrawer() },
            button("ZOOM T") { zoom(1.25f) },
            button("ZOOM W") { zoom(0.8f) },
            button("STATS") { setStats(!showStats) },
        )
        column(
            Gravity.END,
            button("LIGHT") { toggleLight() },
            button("TITLER") { editTitle() },
            recButton,
            button("PLAY") { showRecordings() },
        )

        // Beside the right buttons, where the drawer does not cover it.
        statsView = TextView(this).apply {
            typeface = Typeface.MONOSPACE
            textSize = 11f
            setTextColor(Color.GREEN)
            setBackgroundColor(Color.argb(160, 0, 0, 0))
            setPadding(dp(8), dp(4), dp(8), dp(4))
        }
        root.addView(
            statsView,
            FrameLayout.LayoutParams(WRAP_CONTENT, WRAP_CONTENT, Gravity.TOP or Gravity.END)
                .apply { rightMargin = dp(96) },
        )
        setStats(prefs.getBoolean("stats", false))

        drawer = WebView(this).apply {
            settings.javaScriptEnabled = true
            addJavascriptInterface(Bridge(), "Rarvs")
            loadUrl("file:///android_asset/drawer/index.html")
            visibility = View.GONE
        }
        // Next to the left buttons, so MENU still closes it and the picture stays in view.
        val width = minOf(dp(340), resources.displayMetrics.widthPixels / 2)
        root.addView(
            drawer,
            FrameLayout.LayoutParams(width, MATCH_PARENT, Gravity.START).apply { leftMargin = dp(96) },
        )
        setContentView(root)
    }

    private fun button(label: String, onClick: () -> Unit) = Button(this).apply {
        text = label
        textSize = 12f
        setTextColor(Color.WHITE)
        setBackgroundColor(Color.TRANSPARENT)
        setOnClickListener { onClick() }
    }

    /** Called by the drawer, on the WebView's own thread. */
    private inner class Bridge {
        @JavascriptInterface
        fun defaults(): String = Native.defaultParams()

        @JavascriptInterface
        fun load(): String = prefs.getString("params", "") ?: ""

        @JavascriptInterface
        fun save(json: String) = apply(json)
    }

    private fun apply(json: String) {
        prefs.edit().putString("params", json).apply()
        if (!worker.isShutdown) worker.execute { Native.setParams(handle, json) }
    }

    private fun setStats(show: Boolean) {
        prefs.edit().putBoolean("stats", show).apply()
        statsView.text = "..."
        statsView.visibility = if (show) View.VISIBLE else View.GONE
        if (!worker.isShutdown) worker.execute { profiler.reset() }
        showStats = show
    }

    private fun toggleDrawer() {
        drawer.visibility = if (drawer.visibility == View.VISIBLE) View.GONE else View.VISIBLE
    }

    private fun startCamera() {
        if (!granted(Manifest.permission.CAMERA)) {
            toast("Camera permission is required")
            return
        }
        val future = ProcessCameraProvider.getInstance(this)
        future.addListener({
            val provider = future.get()
            val selector =
                if (front) CameraSelector.DEFAULT_FRONT_CAMERA else CameraSelector.DEFAULT_BACK_CAMERA
            if (!provider.hasCamera(selector)) {
                toast("No such camera")
                return@addListener
            }
            val size = ResolutionStrategy(
                android.util.Size(640, 480),
                ResolutionStrategy.FALLBACK_RULE_CLOSEST_HIGHER_THEN_LOWER,
            )
            val analysis = ImageAnalysis.Builder()
                .setResolutionSelector(ResolutionSelector.Builder().setResolutionStrategy(size).build())
                .setBackpressureStrategy(ImageAnalysis.STRATEGY_KEEP_ONLY_LATEST)
                .build()
            val mirror = front
            analysis.setAnalyzer(worker) { image -> image.use { process(it, mirror) } }
            provider.unbindAll()
            camera = provider.bindToLifecycle(this, selector, analysis)
        }, mainExecutor)
    }

    /** Runs on [worker]. */
    private fun process(image: ImageProxy, mirror: Boolean) {
        val started = System.nanoTime()
        val packed = Native.outputSize(handle)
        val width = packed shr 16
        val height = packed and 0xffff
        var bitmap = picture.picture
        var buffer = output
        if (bitmap == null || bitmap.width != width || bitmap.height != height || buffer == null) {
            bitmap = Bitmap.createBitmap(width, height, Bitmap.Config.ARGB_8888)
            buffer = ByteBuffer.allocateDirect(width * height * 4)
            output = buffer
        }

        val amount = disturbance
        disturbance = 0f
        if (amount > 0f) Native.disturb(handle, amount)

        val (y, u, v) = image.planes
        val ok = Native.pushFrame(
            handle, y.buffer, u.buffer, v.buffer,
            y.rowStride, u.rowStride, u.pixelStride,
            image.width, image.height, image.imageInfo.rotationDegrees, mirror,
            image.imageInfo.timestamp, buffer!!,
        )
        if (!ok) return
        val processed = System.nanoTime()
        synchronized(bitmap!!) {
            buffer.rewind()
            bitmap.copyPixelsFromBuffer(buffer)
        }
        picture.picture = bitmap
        picture.postInvalidate()
        val copied = System.nanoTime()
        recorder?.frame(bitmap)
        if (showStats) profile(started, processed, copied)
    }

    /** Runs on [worker]. */
    private fun profile(started: Long, processed: Long, copied: Long) {
        val now = System.nanoTime()
        fun ms(nanos: Long) = nanos / 1e6
        val app = mapOf(
            "bitmap" to ms(copied - processed),
            "record" to ms(now - copied),
            "draw" to ms(picture.drawNanos),
        )
        val text = profiler.frame(ms(now - started), Native.frameStats(handle), app) ?: return
        Log.i("rarvs-perf", text.replace("\n", " | "))
        runOnUiThread { statsView.text = text }
    }

    private fun disturb(amount: Float) {
        if (amount > disturbance) disturbance = amount
    }

    // Turning or jolting the camera upsets the picture, as in Rarevision VHS.
    override fun onSensorChanged(event: SensorEvent) {
        val (x, y, z) = event.values
        val rate = sqrt(x * x + y * y + z * z) // rad/s
        if (rate > 0.8f) disturb(((rate - 0.8f) / 3f).coerceAtMost(1f))
    }

    override fun onAccuracyChanged(sensor: Sensor?, accuracy: Int) {}

    override fun onResume() {
        super.onResume()
        val sensors = getSystemService(SensorManager::class.java)
        sensors.getDefaultSensor(Sensor.TYPE_GYROSCOPE)?.let {
            sensors.registerListener(this, it, SensorManager.SENSOR_DELAY_GAME)
        }
    }

    override fun onPause() {
        getSystemService(SensorManager::class.java).unregisterListener(this)
        super.onPause()
    }

    override fun onStop() {
        stopRecording()
        super.onStop()
    }

    override fun onDestroy() {
        drawer.destroy()
        worker.execute { Native.destroy(handle) }
        worker.shutdown()
        super.onDestroy()
    }

    private fun zoom(factor: Float) {
        val camera = camera ?: return
        val state = camera.cameraInfo.zoomState.value ?: return
        val ratio = (state.zoomRatio * factor).coerceIn(state.minZoomRatio, state.maxZoomRatio)
        camera.cameraControl.setZoomRatio(ratio)
    }

    private fun toggleLight() {
        val camera = camera ?: return
        if (!camera.cameraInfo.hasFlashUnit()) {
            toast("This camera has no light")
            return
        }
        camera.cameraControl.enableTorch(camera.cameraInfo.torchState.value != 1)
    }

    private fun toggleRecording() {
        if (recButton.currentTextColor == Color.RED) {
            stopRecording()
            return
        }
        recButton.setTextColor(Color.RED)
        val audio = granted(Manifest.permission.RECORD_AUDIO)
        worker.execute {
            recorder = runCatching {
                Recorder(applicationContext, audio) { data, length ->
                    Native.processAudio(handle, data, length)
                }
            }.onFailure {
                android.util.Log.e("rarvs", "cannot record", it)
                runOnUiThread {
                    recButton.setTextColor(Color.WHITE)
                    toast("Cannot record: ${it.message}")
                }
            }.getOrNull()
        }
    }

    private fun stopRecording() {
        recButton.setTextColor(Color.WHITE)
        worker.execute {
            val active = recorder ?: return@execute
            recorder = null
            val uri = runCatching { active.stop() }
                .onFailure { android.util.Log.e("rarvs", "cannot finish the recording", it) }
                .getOrNull()
            runOnUiThread { toast(if (uri != null) "Saved to Movies/rarvs" else "Nothing was recorded") }
        }
    }

    /** Title and date stamp are the OSD parameters, burned onto the tape. */
    private fun editTitle() {
        val titleInput = EditText(this).apply {
            hint = "Title"
            setSingleLine()
            // A full-screen keyboard would hide the picture in landscape.
            imeOptions = EditorInfo.IME_FLAG_NO_EXTRACT_UI
            setText(prefs.getString("title", ""))
        }
        val dateInput = CheckBox(this).apply {
            text = "Date stamp"
            isChecked = prefs.getBoolean("date", true)
        }
        val form = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setPadding(dp(24), dp(8), dp(24), 0)
            addView(titleInput)
            addView(dateInput)
        }
        AlertDialog.Builder(this)
            .setTitle("TITLER")
            .setView(form)
            .setNegativeButton(android.R.string.cancel, null)
            .setPositiveButton(android.R.string.ok) { _, _ ->
                setTitle(titleInput.text.toString(), dateInput.isChecked)
            }
            .show()
    }

    private fun setTitle(title: String, date: Boolean) {
        prefs.edit().putString("title", title).putBoolean("date", date).apply()
        // The title is plain text, so it must not be able to open markup tags.
        val text = title.filterNot { it in "<>{}\n" }.take(32)
        val lines = mutableListOf<String>()
        if (text.isNotEmpty()) lines += "<pos=56,48><edge=black>$text</edge>"
        if (date) {
            lines += "<pos=698,376><align=right><edge=black>{time}</edge>"
            lines += "<pos=698,416><align=right><edge=black>{MON}.{D} {Y}</edge>"
        }
        val params = JSONObject(prefs.getString("params", null) ?: Native.defaultParams())
        params.getJSONObject("osd")
            .put("enabled", lines.isNotEmpty())
            .put("mode", "tape")
            .put("markup", lines.joinToString("\n"))
            .put("start_datetime", SimpleDateFormat("yyyy-MM-dd HH:mm:ss", Locale.US).format(Date()))
        apply(params.toString())
        drawer.evaluateJavascript("window.reload && window.reload()", null)
    }

    private fun showRecordings() {
        val ids = mutableListOf<Long>()
        val names = mutableListOf<String>()
        // Without media permissions this returns only the app's own videos.
        contentResolver.query(
            MediaStore.Video.Media.EXTERNAL_CONTENT_URI,
            arrayOf(MediaStore.Video.Media._ID, MediaStore.Video.Media.DISPLAY_NAME),
            null, null, "${MediaStore.Video.Media.DATE_ADDED} DESC",
        )?.use {
            while (it.moveToNext()) {
                ids += it.getLong(0)
                names += it.getString(1)
            }
        }
        if (ids.isEmpty()) {
            toast("No recordings yet")
            return
        }
        AlertDialog.Builder(this)
            .setTitle("PLAY")
            .setItems(names.toTypedArray()) { _, index ->
                val uri = ContentUris.withAppendedId(MediaStore.Video.Media.EXTERNAL_CONTENT_URI, ids[index])
                val intent = Intent(Intent.ACTION_VIEW)
                    .setDataAndType(uri, "video/mp4")
                    .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
                runCatching { startActivity(intent) }.onFailure { toast("No video player") }
            }
            .show()
    }

    private fun toast(text: String) = Toast.makeText(this, text, Toast.LENGTH_SHORT).show()
}
