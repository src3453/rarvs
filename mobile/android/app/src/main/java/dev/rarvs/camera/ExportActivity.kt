package dev.rarvs.camera

import android.app.AlertDialog
import android.graphics.Color
import android.net.Uri
import android.os.Bundle
import android.util.Log
import android.view.Gravity
import android.view.View
import android.view.ViewGroup.LayoutParams.MATCH_PARENT
import android.view.ViewGroup.LayoutParams.WRAP_CONTENT
import android.view.WindowManager
import android.widget.Button
import android.widget.FrameLayout
import android.widget.LinearLayout
import android.widget.ProgressBar
import android.widget.SeekBar
import android.widget.TextView
import android.widget.Toast
import androidx.activity.ComponentActivity
import androidx.activity.addCallback
import androidx.activity.result.PickVisualMediaRequest
import androidx.activity.result.contract.ActivityResultContracts.PickVisualMedia
import java.util.concurrent.Executors

/**
 * Applies the effect to a video file: preview a frame or play it through, then
 * save it. The preview session and [video] are only used on [worker].
 */
class ExportActivity : ComponentActivity() {
    private val worker = Executors.newSingleThreadExecutor()
    private val prefs by lazy { getSharedPreferences("settings", MODE_PRIVATE) }

    private var handle = 0L
    private lateinit var preview: Picture
    private var video: VideoSource? = null
    private var clockNs = 0L

    private var uri: Uri? = null

    @Volatile
    private var playing = false

    /** Counts starts of playback, so that a stopped loop does not carry on. */
    @Volatile
    private var playback = 0

    @Volatile
    private var exporting = false

    @Volatile
    private var cancel = false

    /** Latest position asked for with the seek bar, or -1. */
    @Volatile
    private var seekTo = -1L

    private var large = false
    private var audio = true

    private lateinit var picture: VhsView
    private lateinit var drawer: SettingsDrawer
    private lateinit var seekBar: SeekBar
    private lateinit var status: TextView
    private lateinit var progress: ProgressBar
    private lateinit var playButton: Button
    private lateinit var saveButton: Button

    /** Controls that are unavailable while exporting. */
    private val editing = mutableListOf<View>()

    private val picker = registerForActivityResult(PickVisualMedia()) { picked ->
        if (picked != null) open(picked) else if (uri == null) finish()
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        window.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
        val params = prefs.getString("params", null) ?: Native.defaultParams()
        worker.execute {
            handle = Native.create(params, true)
            preview = Picture(handle)
        }
        buildUi()
        onBackPressedDispatcher.addCallback(this) { back() }
        // A recreated activity (after process death) has lost the file.
        if (savedInstanceState == null) pick()
    }

    private fun dp(value: Int) = (value * resources.displayMetrics.density).toInt()

    private fun button(label: String, onClick: (Button) -> Unit) = Button(this).apply {
        text = label
        textSize = 12f
        setTextColor(Color.WHITE)
        setBackgroundColor(Color.TRANSPARENT)
        setOnClickListener { onClick(this) }
    }

    private fun buildUi() {
        picture = VhsView(this) {}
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
        val open = button("OPEN") { pick() }
        val menu = button("MENU") {
            drawer.visibility = if (drawer.visibility == View.VISIBLE) View.GONE else View.VISIBLE
        }
        playButton = button("PLAY") { setPlaying(!playing) }
        val size = button("640×480") {
            large = !large
            it.text = if (large) "960×720" else "640×480"
        }
        val sound = button("AUDIO ON") {
            audio = !audio
            it.text = if (audio) "AUDIO ON" else "AUDIO OFF"
        }
        saveButton = button("SAVE") { if (exporting) cancel = true else export() }
        val close = button("BACK") { back() }
        column(Gravity.START, open, menu, playButton)
        column(Gravity.END, size, sound, saveButton, close)

        status = TextView(this).apply {
            setTextColor(Color.WHITE)
            textSize = 12f
            gravity = Gravity.CENTER
        }
        seekBar = SeekBar(this)
        seekBar.setOnSeekBarChangeListener(object : SeekBar.OnSeekBarChangeListener {
            override fun onProgressChanged(bar: SeekBar, value: Int, fromUser: Boolean) {
                if (fromUser) seek(value * 1000L)
            }

            override fun onStartTrackingTouch(bar: SeekBar) = setPlaying(false)
            override fun onStopTrackingTouch(bar: SeekBar) {}
        })
        progress = ProgressBar(this, null, android.R.attr.progressBarStyleHorizontal).apply {
            max = 1000
            visibility = View.GONE
        }
        val bottom = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setBackgroundColor(Color.argb(140, 0, 0, 0))
            addView(status)
            addView(progress, LinearLayout.LayoutParams(MATCH_PARENT, WRAP_CONTENT))
            addView(seekBar, LinearLayout.LayoutParams(MATCH_PARENT, dp(32)))
        }
        root.addView(
            bottom,
            FrameLayout.LayoutParams(MATCH_PARENT, WRAP_CONTENT, Gravity.BOTTOM).apply {
                leftMargin = dp(96)
                rightMargin = dp(96)
            },
        )

        drawer = SettingsDrawer(this) { json ->
            prefs.edit().putString("params", json).apply()
            submit {
                Native.setParams(handle, json)
                // The standard may have changed the picture size.
                val packed = Native.outputSize(handle)
                if (packed != (preview.width shl 16 or preview.height)) preview = Picture(handle)
                if (!playing) render()
            }
        }.apply { visibility = View.GONE }
        val width = minOf(dp(340), resources.displayMetrics.widthPixels / 2)
        root.addView(
            drawer,
            FrameLayout.LayoutParams(width, MATCH_PARENT, Gravity.START).apply { leftMargin = dp(96) },
        )
        editing += listOf(open, menu, playButton, size, sound, seekBar)
        setContentView(root)
    }

    private fun submit(task: () -> Unit) {
        if (!worker.isShutdown) {
            worker.execute { runCatching(task).onFailure { fail("Cannot show the video", it) } }
        }
    }

    private fun fail(what: String, error: Throwable) {
        Log.e("rarvs", what, error)
        runOnUiThread { toast("$what: ${error.message}") }
    }

    private fun pick() {
        setPlaying(false)
        picker.launch(PickVisualMediaRequest(PickVisualMedia.VideoOnly))
    }

    private fun open(picked: Uri) {
        uri = picked
        submit {
            video?.close()
            video = null
            val source = VideoSource(applicationContext, picked)
            video = source
            runOnUiThread {
                seekBar.max = (source.durationUs / 1000).toInt()
                seekBar.progress = 0
            }
            source.seek(0)
            render()
        }
    }

    /** Show the current frame. Runs on [worker]. */
    private fun render() {
        val source = video ?: return
        // A few frames, so that the tape and the receiver settle on this one.
        repeat(3) {
            clockNs += preview.periodNs
            if (!source.push(handle, clockNs, preview.buffer)) return
        }
        show()
        showTime(source)
    }

    private fun show() {
        preview.update()
        picture.picture = preview.bitmap
        picture.postInvalidate()
    }

    private fun showTime(source: VideoSource) {
        fun time(us: Long) = "%d:%02d".format(us / 60_000_000, us / 1_000_000 % 60)
        val position = source.timeUs
        val text = "${time(position)} / ${time(source.durationUs)}"
        runOnUiThread {
            if (!exporting) {
                status.text = text
                seekBar.progress = (position / 1000).toInt()
            }
        }
    }

    private fun seek(timeUs: Long) {
        seekTo = timeUs
        submit {
            // Only the latest position of a drag is worth decoding.
            val target = seekTo
            if (target < 0) return@submit
            seekTo = -1
            if (video?.seek(target) == true) render()
        }
    }

    private fun setPlaying(play: Boolean) {
        playing = play
        playButton.text = if (play) "STOP" else "PLAY"
        if (!play) return
        val id = ++playback
        submit {
            val source = video ?: return@submit
            // Start over from the end.
            if (source.timeUs >= source.durationUs - 200_000) source.seek(0)
            step(id, source.timeUs, System.nanoTime())
        }
    }

    /** Show one frame of playback and queue the next, so settings stay live. Runs on [worker]. */
    private fun step(id: Int, startUs: Long, startNs: Long) {
        val source = video ?: return
        if (!playing || id != playback) return
        val due = startUs + (System.nanoTime() - startNs) / 1000
        // Drop frames the phone is too slow to process, and wait if it is ahead.
        do {
            if (!source.next()) {
                runOnUiThread { setPlaying(false) }
                return
            }
        } while (source.timeUs < due)
        val early = source.timeUs - startUs - (System.nanoTime() - startNs) / 1000
        if (early > 0) Thread.sleep(minOf(early / 1000, 100))
        clockNs += preview.periodNs
        if (source.push(handle, clockNs, preview.buffer)) show()
        showTime(source)
        submit { step(id, startUs, startNs) }
    }

    private fun export() {
        val source = uri ?: return
        setPlaying(false)
        drawer.visibility = View.GONE
        cancel = false
        setExporting(true)
        status.text = "Preparing..."
        val params = prefs.getString("params", null) ?: Native.defaultParams()
        val options = if (large) {
            ExportOptions(960, 720, 16_000_000, audio)
        } else {
            ExportOptions(640, 480, 8_000_000, audio)
        }
        worker.execute {
            val exporter = Exporter(applicationContext, source, params, options, { cancel }) { done, bitmap ->
                if (bitmap != null) {
                    picture.picture = bitmap
                    picture.postInvalidate()
                }
                runOnUiThread {
                    progress.progress = (done * 1000).toInt()
                    status.text = "Saving ${(done * 100).toInt()}%"
                }
            }
            val result = runCatching { exporter.run() }
            result.onFailure { fail("Cannot save", it) }
            runOnUiThread {
                setExporting(false)
                status.text = when {
                    result.isFailure -> "Not saved"
                    result.getOrNull() == null -> "Cancelled"
                    else -> "Saved to Movies/rarvs"
                }
            }
        }
    }

    private fun setExporting(value: Boolean) {
        exporting = value
        editing.forEach {
            it.isEnabled = !value
            it.alpha = if (value) 0.3f else 1f
        }
        progress.progress = 0
        progress.visibility = if (value) View.VISIBLE else View.GONE
        seekBar.visibility = if (value) View.GONE else View.VISIBLE
        saveButton.text = if (value) "CANCEL" else "SAVE"
    }

    private fun back() {
        if (exporting) {
            AlertDialog.Builder(this)
                .setMessage("Cancel the export?")
                .setNegativeButton(android.R.string.cancel, null)
                .setPositiveButton(android.R.string.ok) { _, _ -> finish() }
                .show()
        } else if (drawer.visibility == View.VISIBLE) {
            drawer.visibility = View.GONE
        } else {
            finish()
        }
    }

    override fun onStop() {
        setPlaying(false)
        super.onStop()
    }

    override fun onDestroy() {
        cancel = true
        playing = false
        drawer.destroy()
        worker.execute {
            video?.close()
            Native.destroy(handle)
        }
        worker.shutdown()
        super.onDestroy()
    }

    private fun toast(text: String) = Toast.makeText(this, text, Toast.LENGTH_LONG).show()
}
