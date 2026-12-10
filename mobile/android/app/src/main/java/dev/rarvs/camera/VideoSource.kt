package dev.rarvs.camera

import android.content.Context
import android.graphics.Bitmap
import android.graphics.ImageFormat
import android.media.Image
import android.media.MediaFormat
import android.media.MediaMetadataRetriever
import android.net.Uri
import java.nio.ByteBuffer

/** The video track of a file, decoded into frames the native session accepts. */
class VideoSource(context: Context, uri: Uri) : AutoCloseable {
    val durationUs: Long
    private val rotation: Int
    private val decoder: MediaDecoder

    /** The current frame, valid until [next] or [seek]. */
    private var image: Image? = null

    /** Presentation time of the current frame. */
    var timeUs = 0L
        private set

    init {
        val retriever = MediaMetadataRetriever()
        try {
            retriever.setDataSource(context, uri)
            rotation = retriever.extractMetadata(MediaMetadataRetriever.METADATA_KEY_VIDEO_ROTATION)?.toInt() ?: 0
            durationUs = (retriever.extractMetadata(MediaMetadataRetriever.METADATA_KEY_DURATION)?.toLong() ?: 0) * 1000
        } finally {
            retriever.release()
        }
        decoder = checkNotNull(MediaDecoder.open(context, uri, "video/")) { "no video track" }
    }

    /** Move to the next frame. False at the end, where there is no current frame. */
    fun next(): Boolean {
        image?.close()
        image = null
        val index = decoder.next()
        if (index < 0) return false
        val frame = checkNotNull(decoder.codec.getOutputImage(index)) { "the decoder gives no picture" }
        check(frame.format == ImageFormat.YUV_420_888) { "10-bit (HDR) video is not supported" }
        image = frame
        timeUs = decoder.info.presentationTimeUs
        return true
    }

    /** Move to the first frame at or after [target], or the last one. */
    fun seek(target: Long): Boolean {
        // The last frame starts before the duration, so never ask for more.
        val limit = target.coerceIn(0, maxOf(0, durationUs - 100_000))
        image?.close()
        image = null
        decoder.seek(limit)
        do {
            if (!next()) return false
        } while (timeUs < limit)
        return true
    }

    /** Process the current frame and write the picture into [output]. */
    fun push(handle: Long, timestampNs: Long, output: ByteBuffer): Boolean {
        val frame = image ?: return false
        val crop = frame.cropRect
        val format = decoder.codec.outputFormat
        // Video is limited range unless it says otherwise.
        val limited = !format.containsKey(MediaFormat.KEY_COLOR_RANGE) ||
            format.getInteger(MediaFormat.KEY_COLOR_RANGE) != MediaFormat.COLOR_RANGE_FULL
        val (y, u, v) = frame.planes

        fun cropped(plane: Image.Plane, shift: Int): ByteBuffer {
            val offset = (crop.top shr shift) * plane.rowStride + (crop.left shr shift) * plane.pixelStride
            return plane.buffer.duplicate().apply { position(offset) }.slice()
        }
        return Native.pushFrame(
            handle, cropped(y, 0), cropped(u, 1), cropped(v, 1),
            y.rowStride, u.rowStride, u.pixelStride,
            crop.width(), crop.height(), rotation, false, limited,
            timestampNs, output,
        )
    }

    override fun close() {
        image?.close()
        image = null
        decoder.close()
    }
}

/** The processed picture of one native session. */
class Picture(handle: Long) {
    val width: Int
    val height: Int
    val buffer: ByteBuffer
    val bitmap: Bitmap

    /** Frame period of the session's television standard. */
    val periodNs: Long

    init {
        val packed = Native.outputSize(handle)
        width = packed shr 16
        height = packed and 0xffff
        buffer = ByteBuffer.allocateDirect(width * height * 4)
        bitmap = Bitmap.createBitmap(width, height, Bitmap.Config.ARGB_8888)
        // 576 lines is PAL.
        periodNs = if (height == 576) 40_000_000L else 33_366_667L
    }

    fun update() = synchronized(bitmap) {
        buffer.rewind()
        bitmap.copyPixelsFromBuffer(buffer)
    }
}
