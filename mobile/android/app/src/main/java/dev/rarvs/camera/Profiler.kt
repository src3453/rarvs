package dev.rarvs.camera

import android.os.SystemClock
import org.json.JSONObject
import java.util.Locale

/** Averages frame timings over half a second. Used on one thread only. */
class Profiler {
    private var since = 0L
    private var frames = 0
    private var worst = 0.0
    private val sums = LinkedHashMap<String, Double>()

    /** Forget the current window, e.g. after the overlay was hidden. */
    fun reset() {
        since = SystemClock.elapsedRealtimeNanos()
        frames = 0
        worst = 0.0
        sums.clear()
    }

    /**
     * Add one frame: [total] and [app] are milliseconds spent in the app,
     * [native] is [Native.frameStats]. Returns the overlay text when a window ends.
     */
    fun frame(total: Double, native: String, app: Map<String, Double>): String? {
        val stats = JSONObject(native)
        for (key in stats.keys()) add(key, stats.getDouble(key))
        for ((key, value) in app) add(key, value)
        add(TOTAL, total)
        worst = maxOf(worst, total)
        frames++

        val seconds = (SystemClock.elapsedRealtimeNanos() - since) / 1e9
        if (seconds < 0.5) return null
        val text = buildString {
            append(line("FPS %.1f   fields %.1f/s", frames / seconds, sum("fields") / seconds))
            append(line("   GPU %.0f%%", 100 * sum("onGpu") / frames))
            append(line("\nframe  %6.1f ms  max %.1f", sum(TOTAL) / frames, worst))
            for (key in STAGES) append(line("\n%-8s %6.2f", key, sum(key) / frames))
        }
        reset()
        return text
    }

    private fun add(key: String, value: Double) {
        sums[key] = sum(key) + value
    }

    private fun sum(key: String) = sums[key] ?: 0.0

    private fun line(format: String, vararg values: Any) = String.format(Locale.US, format, *values)

    private companion object {
        const val TOTAL = "total"

        /** Rows of the overlay, in processing order. */
        val STAGES = listOf(
            "convert", "input", "camera", "encode", "tape", "rf", "decode", "capture", "gpu",
            "bitmap", "record", "draw",
        )
    }
}
