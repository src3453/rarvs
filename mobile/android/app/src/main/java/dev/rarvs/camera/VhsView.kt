package dev.rarvs.camera

import android.annotation.SuppressLint
import android.content.Context
import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.Paint
import android.graphics.RectF
import android.view.MotionEvent
import android.view.View
import kotlin.math.hypot
import kotlin.math.min

/** Shows the picture in a 4:3 box and reports swipes across it. */
class VhsView(context: Context, private val onSwipe: (Float) -> Unit) : View(context) {
    /** Written by the camera thread; lock it while reading or writing pixels. */
    @Volatile
    var picture: Bitmap? = null

    /** Time the last [onDraw] took on the UI thread (GPU time not included). */
    @Volatile
    var drawNanos = 0L
        private set

    private val paint = Paint(Paint.FILTER_BITMAP_FLAG)
    private val box = RectF()
    private var lastX = 0f
    private var lastY = 0f

    override fun onDraw(canvas: Canvas) {
        val started = System.nanoTime()
        canvas.drawColor(Color.BLACK)
        val bitmap = picture ?: return
        val w = min(width.toFloat(), height * 4f / 3f)
        val h = w * 3f / 4f
        box.set((width - w) / 2, (height - h) / 2, (width + w) / 2, (height + h) / 2)
        synchronized(bitmap) { canvas.drawBitmap(bitmap, null, box, paint) }
        drawNanos = System.nanoTime() - started
    }

    @SuppressLint("ClickableViewAccessibility") // swiping has no click equivalent
    override fun onTouchEvent(event: MotionEvent): Boolean {
        if (event.actionMasked == MotionEvent.ACTION_MOVE) {
            val distance = hypot(event.x - lastX, event.y - lastY)
            // A move of 1/10 of the height per event upsets the picture fully.
            onSwipe(min(1f, distance / (height * 0.1f)))
        }
        lastX = event.x
        lastY = event.y
        return true
    }
}
