package dev.rarvs.camera

import android.annotation.SuppressLint
import android.content.ContentValues
import android.content.Context
import android.graphics.Bitmap
import android.graphics.Rect
import android.media.AudioFormat
import android.media.AudioRecord
import android.media.MediaCodec
import android.media.MediaCodecInfo
import android.media.MediaFormat
import android.media.MediaMuxer
import android.media.MediaRecorder
import android.net.Uri
import android.provider.MediaStore
import android.view.Surface
import java.nio.ByteBuffer
import java.nio.ByteOrder
import java.nio.FloatBuffer
import java.text.SimpleDateFormat
import java.util.Date
import java.util.Locale
import kotlin.concurrent.thread

private const val WIDTH = 640
private const val HEIGHT = 480
private const val SAMPLE_RATE = 48_000
private const val AUDIO_CHUNK = 1024

/**
 * Records the processed picture, and the microphone if [withAudio], into an MP4
 * in Movies/rarvs. [frame] and [stop] must be called from one thread.
 */
class Recorder(
    context: Context,
    withAudio: Boolean,
    private val processAudio: (ByteBuffer, Int) -> Unit,
) {
    private val resolver = context.contentResolver
    private val uri: Uri
    private val muxer: MediaMuxer
    private val video: MediaCodec
    private val surface: Surface
    private val audio: MediaCodec?
    private var videoTrack = -1
    private var audioTrack = -1
    private var muxing = false
    private var samplesWritten = false
    private var audioThread: Thread? = null

    private class Sample(val isVideo: Boolean, val data: ByteBuffer, val info: MediaCodec.BufferInfo)

    /** Encoded output produced before both tracks were known. */
    private val pending = mutableListOf<Sample>()

    @Volatile
    private var running = true

    init {
        val name = "rarvs_" + SimpleDateFormat("yyyyMMdd_HHmmss", Locale.US).format(Date()) + ".mp4"
        val values = ContentValues().apply {
            put(MediaStore.Video.Media.DISPLAY_NAME, name)
            put(MediaStore.Video.Media.MIME_TYPE, "video/mp4")
            put(MediaStore.Video.Media.RELATIVE_PATH, "Movies/rarvs")
            put(MediaStore.Video.Media.IS_PENDING, 1)
        }
        uri = checkNotNull(resolver.insert(MediaStore.Video.Media.EXTERNAL_CONTENT_URI, values))
        muxer = checkNotNull(resolver.openFileDescriptor(uri, "rw")).use {
            MediaMuxer(it.fileDescriptor, MediaMuxer.OutputFormat.MUXER_OUTPUT_MPEG_4)
        }

        val videoFormat = MediaFormat.createVideoFormat(MediaFormat.MIMETYPE_VIDEO_AVC, WIDTH, HEIGHT).apply {
            setInteger(MediaFormat.KEY_COLOR_FORMAT, MediaCodecInfo.CodecCapabilities.COLOR_FormatSurface)
            // Tape noise is hard to compress; a low bit rate would smear it.
            setInteger(MediaFormat.KEY_BIT_RATE, 8_000_000)
            setInteger(MediaFormat.KEY_FRAME_RATE, 30)
            setInteger(MediaFormat.KEY_I_FRAME_INTERVAL, 1)
        }
        video = MediaCodec.createEncoderByType(MediaFormat.MIMETYPE_VIDEO_AVC)
        video.configure(videoFormat, null, null, MediaCodec.CONFIGURE_FLAG_ENCODE)
        surface = video.createInputSurface()
        video.start()

        audio = if (withAudio) {
            val format = MediaFormat.createAudioFormat(MediaFormat.MIMETYPE_AUDIO_AAC, SAMPLE_RATE, 2).apply {
                setInteger(MediaFormat.KEY_AAC_PROFILE, MediaCodecInfo.CodecProfileLevel.AACObjectLC)
                setInteger(MediaFormat.KEY_BIT_RATE, 192_000)
                setInteger(MediaFormat.KEY_MAX_INPUT_SIZE, AUDIO_CHUNK * 4)
            }
            MediaCodec.createEncoderByType(MediaFormat.MIMETYPE_AUDIO_AAC).also {
                it.configure(format, null, null, MediaCodec.CONFIGURE_FLAG_ENCODE)
                it.start()
                audioThread = thread(name = "rarvs-audio") { recordAudio(it) }
            }
        } else {
            null
        }
    }

    fun frame(bitmap: Bitmap) {
        val canvas = surface.lockHardwareCanvas()
        canvas.drawBitmap(bitmap, null, Rect(0, 0, WIDTH, HEIGHT), null)
        surface.unlockCanvasAndPost(canvas)
        drain(video, isVideo = true, end = false)
    }

    /** Finish the file. Returns null if nothing playable was recorded. */
    fun stop(): Uri? {
        running = false
        audioThread?.join()
        video.signalEndOfInputStream()
        drain(video, isVideo = true, end = true)
        video.stop()
        video.release()
        audio?.stop()
        audio?.release()
        surface.release()
        val ok = samplesWritten && runCatching { muxer.stop() }.isSuccess
        muxer.release()
        if (!ok) {
            resolver.delete(uri, null, null)
            return null
        }
        resolver.update(uri, ContentValues().apply { put(MediaStore.Video.Media.IS_PENDING, 0) }, null, null)
        return uri
    }

    private fun drain(codec: MediaCodec, isVideo: Boolean, end: Boolean) {
        val info = MediaCodec.BufferInfo()
        var idle = 0
        while (true) {
            val index = codec.dequeueOutputBuffer(info, if (end) 10_000L else 0L)
            if (index == MediaCodec.INFO_TRY_AGAIN_LATER) {
                // Give up after a second so a stuck encoder cannot hang the app.
                if (!end || ++idle > 100) return
            } else if (index == MediaCodec.INFO_OUTPUT_FORMAT_CHANGED) {
                addTrack(codec.outputFormat, isVideo)
            } else if (index >= 0) {
                val config = info.flags and MediaCodec.BUFFER_FLAG_CODEC_CONFIG != 0
                if (info.size > 0 && !config) {
                    write(isVideo, checkNotNull(codec.getOutputBuffer(index)), info)
                }
                codec.releaseOutputBuffer(index, false)
                if (info.flags and MediaCodec.BUFFER_FLAG_END_OF_STREAM != 0) return
            }
        }
    }

    @Synchronized
    private fun addTrack(format: MediaFormat, isVideo: Boolean) {
        if (isVideo) videoTrack = muxer.addTrack(format) else audioTrack = muxer.addTrack(format)
        if (videoTrack >= 0 && (audio == null || audioTrack >= 0)) {
            muxer.start()
            muxing = true
            pending.forEach { write(it.isVideo, it.data, it.info) }
            pending.clear()
        }
    }

    // The first video sample is the key frame the file cannot do without, so
    // nothing may be dropped while the other encoder is still starting.
    @Synchronized
    private fun write(isVideo: Boolean, data: ByteBuffer, info: MediaCodec.BufferInfo) {
        data.position(info.offset).limit(info.offset + info.size)
        if (!muxing) {
            val copy = ByteBuffer.allocateDirect(info.size).put(data)
            copy.flip()
            val moved = MediaCodec.BufferInfo()
            moved.set(0, info.size, info.presentationTimeUs, info.flags)
            pending += Sample(isVideo, copy, moved)
            return
        }
        muxer.writeSampleData(if (isVideo) videoTrack else audioTrack, data, info)
        if (isVideo) samplesWritten = true
    }

    @SuppressLint("MissingPermission") // withAudio is only true once granted
    private fun recordAudio(codec: MediaCodec) {
        val minSize = AudioRecord.getMinBufferSize(
            SAMPLE_RATE, AudioFormat.CHANNEL_IN_MONO, AudioFormat.ENCODING_PCM_FLOAT,
        )
        val record = AudioRecord(
            MediaRecorder.AudioSource.CAMCORDER, SAMPLE_RATE, AudioFormat.CHANNEL_IN_MONO,
            AudioFormat.ENCODING_PCM_FLOAT, maxOf(minSize, SAMPLE_RATE * 2),
        )
        val mono = FloatArray(AUDIO_CHUNK)
        val stereo = ByteBuffer.allocateDirect(AUDIO_CHUNK * 8).order(ByteOrder.nativeOrder())
        val floats = stereo.asFloatBuffer()
        // Video surface timestamps use the same monotonic clock.
        val startUs = System.nanoTime() / 1000
        var frames = 0L
        record.startRecording()
        while (running) {
            val read = record.read(mono, 0, AUDIO_CHUNK, AudioRecord.READ_BLOCKING)
            if (read <= 0) break
            floats.clear()
            for (i in 0 until read) {
                floats.put(mono[i])
                floats.put(mono[i])
            }
            floats.flip()
            processAudio(stereo, read * 8)
            queueAudio(codec, floats, startUs + frames * 1_000_000 / SAMPLE_RATE)
            frames += read
            drain(codec, isVideo = false, end = false)
        }
        record.stop()
        record.release()
        val index = codec.dequeueInputBuffer(100_000)
        if (index >= 0) {
            codec.queueInputBuffer(
                index, 0, 0, startUs + frames * 1_000_000 / SAMPLE_RATE,
                MediaCodec.BUFFER_FLAG_END_OF_STREAM,
            )
            drain(codec, isVideo = false, end = true)
        }
    }

    private fun queueAudio(codec: MediaCodec, samples: FloatBuffer, timeUs: Long) {
        val index = codec.dequeueInputBuffer(100_000)
        if (index < 0) return
        val input = checkNotNull(codec.getInputBuffer(index)).order(ByteOrder.nativeOrder())
        input.clear()
        while (samples.hasRemaining()) {
            input.putShort((samples.get().coerceIn(-1f, 1f) * 32767f).toInt().toShort())
        }
        codec.queueInputBuffer(index, 0, input.position(), timeUs, 0)
    }
}
