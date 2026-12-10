package dev.rarvs.camera

import android.content.ContentValues
import android.content.Context
import android.graphics.Bitmap
import android.media.AudioFormat
import android.media.MediaCodec
import android.media.MediaCodecInfo
import android.media.MediaFormat
import android.media.MediaMuxer
import android.net.Uri
import android.provider.MediaStore
import java.nio.ByteBuffer
import java.nio.ByteOrder
import java.text.SimpleDateFormat
import java.util.Date
import java.util.Locale

private const val SAMPLE_RATE = 48_000
private const val AUDIO_CHUNK = 1024

class ExportOptions(val width: Int, val height: Int, val bitRate: Int, val audio: Boolean)

/** An AAC or AVC encoder that hands each output sample to [onSample]. */
private class Encoder(
    format: MediaFormat,
    private val onFormat: (MediaFormat) -> Unit,
    private val onSample: (ByteBuffer, MediaCodec.BufferInfo) -> Unit,
) : AutoCloseable {
    private val codec = MediaCodec.createEncoderByType(checkNotNull(format.getString(MediaFormat.KEY_MIME)))
    private val info = MediaCodec.BufferInfo()
    private var ended = false

    init {
        try {
            codec.configure(format, null, null, MediaCodec.CONFIGURE_FLAG_ENCODE)
            codec.start()
        } catch (e: Exception) {
            codec.release()
            throw e
        }
    }

    private fun drain(timeoutUs: Long) {
        while (!ended) {
            val index = codec.dequeueOutputBuffer(info, timeoutUs)
            if (index == MediaCodec.INFO_OUTPUT_FORMAT_CHANGED) {
                onFormat(codec.outputFormat)
            } else if (index >= 0) {
                if (info.size > 0 && info.flags and MediaCodec.BUFFER_FLAG_CODEC_CONFIG == 0) {
                    val data = checkNotNull(codec.getOutputBuffer(index))
                    data.position(info.offset).limit(info.offset + info.size)
                    onSample(data, info)
                }
                ended = info.flags and MediaCodec.BUFFER_FLAG_END_OF_STREAM != 0
                codec.releaseOutputBuffer(index, false)
            } else if (index == MediaCodec.INFO_TRY_AGAIN_LATER) {
                return
            }
        }
    }

    private fun inputIndex(): Int {
        repeat(1000) {
            val index = codec.dequeueInputBuffer(10_000)
            if (index >= 0) return index
            drain(0)
        }
        error("the encoder stopped responding")
    }

    /** [fill] writes the input buffer of the given index and returns its size. */
    fun queue(timeUs: Long, fill: (MediaCodec, Int) -> Int) {
        val index = inputIndex()
        codec.queueInputBuffer(index, 0, fill(codec, index), timeUs, 0)
        drain(0)
    }

    /** Signal the end and wait for the remaining output. */
    fun finish(timeUs: Long) {
        codec.queueInputBuffer(inputIndex(), 0, 0, timeUs, MediaCodec.BUFFER_FLAG_END_OF_STREAM)
        var idle = 0
        while (!ended) {
            drain(10_000)
            check(++idle < 1000) { "the encoder did not finish" }
        }
    }

    override fun close() {
        runCatching { codec.stop() }
        codec.release()
    }
}

private class Sample(val data: ByteBuffer, val info: MediaCodec.BufferInfo)

private class AudioTrack(val format: MediaFormat, val samples: List<Sample>)

/**
 * Runs every frame of [source] through a new session with [params] and saves
 * the result as an MP4 in Movies/rarvs. Blocks until done.
 */
class Exporter(
    private val context: Context,
    private val source: Uri,
    private val params: String,
    private val options: ExportOptions,
    private val cancelled: () -> Boolean,
    private val progress: (Float, Bitmap?) -> Unit,
) {
    /** Returns null if cancelled. */
    fun run(): Uri? {
        val handle = Native.create(params, true)
        try {
            // Kept in memory: both tracks must be known before the muxer starts.
            val audio = if (options.audio) encodeAudio(handle) else null
            if (cancelled()) return null
            return save(handle, audio)
        } finally {
            Native.destroy(handle)
        }
    }

    private fun save(handle: Long, audio: AudioTrack?): Uri? {
        val resolver = context.contentResolver
        val name = "rarvs_" + SimpleDateFormat("yyyyMMdd_HHmmss", Locale.US).format(Date()) + ".mp4"
        val values = ContentValues().apply {
            put(MediaStore.Video.Media.DISPLAY_NAME, name)
            put(MediaStore.Video.Media.MIME_TYPE, "video/mp4")
            put(MediaStore.Video.Media.RELATIVE_PATH, "Movies/rarvs")
            put(MediaStore.Video.Media.IS_PENDING, 1)
        }
        val uri = checkNotNull(resolver.insert(MediaStore.Video.Media.EXTERNAL_CONTENT_URI, values))
        var saved = false
        try {
            checkNotNull(resolver.openFileDescriptor(uri, "rw")).use { file ->
                val muxer = MediaMuxer(file.fileDescriptor, MediaMuxer.OutputFormat.MUXER_OUTPUT_MPEG_4)
                try {
                    saved = encodeVideo(handle, audio, muxer)
                } finally {
                    muxer.release()
                }
            }
            if (saved) {
                resolver.update(uri, ContentValues().apply { put(MediaStore.Video.Media.IS_PENDING, 0) }, null, null)
            }
        } finally {
            if (!saved) resolver.delete(uri, null, null)
        }
        return if (saved) uri else null
    }

    /** False if cancelled. */
    private fun encodeVideo(handle: Long, audio: AudioTrack?, muxer: MediaMuxer): Boolean {
        val picture = Picture(handle)
        val pal = picture.height == 576
        val format = MediaFormat.createVideoFormat(MediaFormat.MIMETYPE_VIDEO_AVC, options.width, options.height)
        format.setInteger(MediaFormat.KEY_COLOR_FORMAT, MediaCodecInfo.CodecCapabilities.COLOR_FormatYUV420Flexible)
        format.setInteger(MediaFormat.KEY_BIT_RATE, options.bitRate)
        format.setInteger(MediaFormat.KEY_FRAME_RATE, if (pal) 25 else 30)
        format.setInteger(MediaFormat.KEY_I_FRAME_INTERVAL, 1)
        format.setInteger(
            MediaFormat.KEY_COLOR_STANDARD,
            if (pal) MediaFormat.COLOR_STANDARD_BT601_PAL else MediaFormat.COLOR_STANDARD_BT601_NTSC,
        )
        format.setInteger(MediaFormat.KEY_COLOR_RANGE, MediaFormat.COLOR_RANGE_LIMITED)
        format.setInteger(MediaFormat.KEY_COLOR_TRANSFER, MediaFormat.COLOR_TRANSFER_SDR_VIDEO)

        var videoTrack = -1
        var audioTrack = -1
        var audioNext = 0

        // Interleave the finished audio with the video written so far.
        fun writeAudio(untilUs: Long) {
            val samples = audio?.samples ?: return
            while (audioNext < samples.size && samples[audioNext].info.presentationTimeUs <= untilUs) {
                val sample = samples[audioNext++]
                muxer.writeSampleData(audioTrack, sample.data, sample.info)
            }
        }
        val onFormat = { output: MediaFormat ->
            videoTrack = muxer.addTrack(output)
            if (audio != null) audioTrack = muxer.addTrack(audio.format)
            muxer.start()
        }
        val onSample = { data: ByteBuffer, info: MediaCodec.BufferInfo ->
            writeAudio(info.presentationTimeUs)
            muxer.writeSampleData(videoTrack, data, info)
        }

        var frames = 0L
        fun timeUs() = frames * picture.periodNs / 1000
        Encoder(format, onFormat, onSample).use { encoder ->
            VideoSource(context, source).use { video ->
                var startUs = -1L
                var shown = 0L
                while (video.next()) {
                    if (startUs < 0) startUs = video.timeUs
                    // One output frame per field pair. A source frame fills every
                    // slot up to its own time; extra source frames are dropped.
                    while (timeUs() <= video.timeUs - startUs) {
                        if (cancelled()) return false
                        check(video.push(handle, frames * picture.periodNs, picture.buffer)) {
                            "cannot process the picture"
                        }
                        encoder.queue(timeUs()) { codec, index -> fill(codec, index, picture) }
                        frames++
                        // Show the work in progress a few times a second.
                        val now = System.nanoTime()
                        if (now - shown > 200_000_000L) {
                            shown = now
                            picture.update()
                            val done = (video.timeUs - startUs).toFloat() / maxOf(1, video.durationUs)
                            progress(done.coerceIn(0f, 1f), picture.bitmap)
                        }
                    }
                }
            }
            check(frames > 0) { "the video has no frames" }
            encoder.finish(timeUs())
        }
        writeAudio(timeUs())
        muxer.stop()
        progress(1f, null)
        return true
    }

    private fun fill(codec: MediaCodec, index: Int, picture: Picture): Int {
        val input = checkNotNull(codec.getInputImage(index))
        val (y, u, v) = input.planes
        check(
            Native.toYuv(
                picture.buffer, picture.width, picture.height,
                y.buffer, u.buffer, v.buffer,
                y.rowStride, y.pixelStride, u.rowStride, u.pixelStride,
                options.width, options.height,
            ),
        ) { "unsupported encoder input" }
        return options.width * options.height * 3 / 2
    }

    /** Decode, resample to 48 kHz stereo, degrade and encode the sound. Null if there is none. */
    private fun encodeAudio(handle: Long): AudioTrack? {
        val decoder = MediaDecoder.open(context, source, "audio/") ?: return null
        val format = MediaFormat.createAudioFormat(MediaFormat.MIMETYPE_AUDIO_AAC, SAMPLE_RATE, 2)
        format.setInteger(MediaFormat.KEY_AAC_PROFILE, MediaCodecInfo.CodecProfileLevel.AACObjectLC)
        format.setInteger(MediaFormat.KEY_BIT_RATE, 192_000)
        format.setInteger(MediaFormat.KEY_MAX_INPUT_SIZE, AUDIO_CHUNK * 4)

        val samples = mutableListOf<Sample>()
        var outputFormat: MediaFormat? = null
        val onSample = { data: ByteBuffer, info: MediaCodec.BufferInfo ->
            val copy = ByteBuffer.allocateDirect(info.size).put(data)
            copy.flip()
            val moved = MediaCodec.BufferInfo()
            moved.set(0, info.size, info.presentationTimeUs, info.flags)
            samples += Sample(copy, moved)
            Unit
        }

        val chunk = ByteBuffer.allocateDirect(AUDIO_CHUNK * 8).order(ByteOrder.nativeOrder())
        val floats = chunk.asFloatBuffer()
        var written = 0L
        fun timeUs() = written * 1_000_000 / SAMPLE_RATE

        fun flush(encoder: Encoder) {
            val count = floats.position() / 2
            if (count == 0) return
            Native.processAudio(handle, chunk, count * 8)
            encoder.queue(timeUs()) { codec, index ->
                val input = checkNotNull(codec.getInputBuffer(index)).order(ByteOrder.nativeOrder())
                input.clear()
                for (i in 0 until count * 2) {
                    input.putShort((floats.get(i).coerceIn(-1f, 1f) * 32767f).toInt().toShort())
                }
                count * 4
            }
            written += count
            floats.clear()
        }

        decoder.use {
            Encoder(format, { outputFormat = it }, onSample).use { encoder ->
                // Linear resampling; [position] is relative to [last].
                var position = 1.0
                var last = floatArrayOf(0f, 0f)
                while (!cancelled()) {
                    val index = decoder.next()
                    if (index < 0) break
                    val pcm = decoder.codec.outputFormat
                    val rate = pcm.getInteger(MediaFormat.KEY_SAMPLE_RATE)
                    val channels = pcm.getInteger(MediaFormat.KEY_CHANNEL_COUNT)
                    val isFloat = pcm.containsKey(MediaFormat.KEY_PCM_ENCODING) &&
                        pcm.getInteger(MediaFormat.KEY_PCM_ENCODING) == AudioFormat.ENCODING_PCM_FLOAT
                    val data = checkNotNull(decoder.codec.getOutputBuffer(index))
                    data.position(decoder.info.offset).limit(decoder.info.offset + decoder.info.size)
                    val raw = data.slice().order(ByteOrder.nativeOrder())
                    val width = if (isFloat) 4 else 2
                    val frames = decoder.info.size / (width * channels)

                    // Frame 0 is the last one of the previous buffer.
                    fun sample(frame: Int, channel: Int): Float {
                        if (frame == 0) return last[channel]
                        val at = ((frame - 1) * channels + minOf(channel, channels - 1)) * width
                        return if (isFloat) raw.getFloat(at) else raw.getShort(at) / 32768f
                    }
                    val step = rate.toDouble() / SAMPLE_RATE
                    while (position < frames) {
                        val i = position.toInt()
                        val t = (position - i).toFloat()
                        for (c in 0..1) {
                            val a = sample(i, c)
                            floats.put(a + (sample(i + 1, c) - a) * t)
                        }
                        position += step
                        if (!floats.hasRemaining()) flush(encoder)
                    }
                    if (frames > 0) {
                        last = floatArrayOf(sample(frames, 0), sample(frames, 1))
                        position -= frames
                    }
                }
                flush(encoder)
                encoder.finish(timeUs())
            }
        }
        val track = outputFormat ?: return null
        return if (samples.isEmpty()) null else AudioTrack(track, samples)
    }
}
