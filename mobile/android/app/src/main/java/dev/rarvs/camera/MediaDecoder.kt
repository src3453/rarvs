package dev.rarvs.camera

import android.content.Context
import android.media.MediaCodec
import android.media.MediaCodecInfo
import android.media.MediaExtractor
import android.media.MediaFormat
import android.net.Uri

/** Decodes the first track of a file whose MIME type starts with a prefix, one buffer at a time. */
class MediaDecoder private constructor(
    private val extractor: MediaExtractor,
    format: MediaFormat,
) : AutoCloseable {
    val codec: MediaCodec = MediaCodec.createDecoderByType(checkNotNull(format.getString(MediaFormat.KEY_MIME)))
    val info = MediaCodec.BufferInfo()

    /** The output buffer handed out by [next], or -1. */
    private var held = -1
    private var inputDone = false
    private var outputDone = false

    /** Flushing before the first output would drop the codec's setup data. */
    private var decoded = false

    init {
        if (format.getString(MediaFormat.KEY_MIME)!!.startsWith("video/")) {
            format.setInteger(MediaFormat.KEY_COLOR_FORMAT, MediaCodecInfo.CodecCapabilities.COLOR_FormatYUV420Flexible)
        }
        codec.configure(format, null, null, 0)
        codec.start()
    }

    /** Continue from the sync frame at or before [timeUs]. */
    fun seek(timeUs: Long) {
        extractor.seekTo(timeUs, MediaExtractor.SEEK_TO_PREVIOUS_SYNC)
        if (decoded) codec.flush()
        held = -1
        inputDone = false
        outputDone = false
    }

    /**
     * The index of the next output buffer, described by [info], or -1 at the
     * end. It stays valid until the next call of [next] or [seek].
     */
    fun next(): Int {
        if (held >= 0) {
            codec.releaseOutputBuffer(held, false)
            held = -1
        }
        var idle = 0
        while (!outputDone) {
            if (!inputDone) feed()
            val index = codec.dequeueOutputBuffer(info, 10_000L)
            if (index >= 0) {
                outputDone = info.flags and MediaCodec.BUFFER_FLAG_END_OF_STREAM != 0
                if (info.size > 0) {
                    held = index
                    decoded = true
                    return index
                }
                codec.releaseOutputBuffer(index, false)
            } else if (index == MediaCodec.INFO_TRY_AGAIN_LATER) {
                check(++idle < 500) { "the decoder stopped responding" }
            }
        }
        return -1
    }

    private fun feed() {
        val index = codec.dequeueInputBuffer(0)
        if (index < 0) return
        val size = extractor.readSampleData(checkNotNull(codec.getInputBuffer(index)), 0)
        if (size < 0) {
            codec.queueInputBuffer(index, 0, 0, 0, MediaCodec.BUFFER_FLAG_END_OF_STREAM)
            inputDone = true
        } else {
            codec.queueInputBuffer(index, 0, size, extractor.sampleTime, 0)
            extractor.advance()
        }
    }

    override fun close() {
        runCatching { codec.stop() }
        codec.release()
        extractor.release()
    }

    companion object {
        /** Null if the file has no such track. */
        fun open(context: Context, uri: Uri, type: String): MediaDecoder? {
            val extractor = MediaExtractor()
            var opened = false
            try {
                extractor.setDataSource(context, uri, null)
                for (i in 0 until extractor.trackCount) {
                    val format = extractor.getTrackFormat(i)
                    if (format.getString(MediaFormat.KEY_MIME)?.startsWith(type) == true) {
                        extractor.selectTrack(i)
                        return MediaDecoder(extractor, format).also { opened = true }
                    }
                }
                return null
            } finally {
                if (!opened) extractor.release()
            }
        }
    }
}
