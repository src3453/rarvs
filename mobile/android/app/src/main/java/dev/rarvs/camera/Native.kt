package dev.rarvs.camera

import java.nio.ByteBuffer

/** JNI functions of crates/rarvs-mobile. All buffers must be direct. */
object Native {
    init {
        System.loadLibrary("rarvs_mobile")
    }

    external fun defaultParams(): String
    /** [offline] is for video files: no overlap, so no picture is a frame late. */
    external fun create(paramsJson: String, offline: Boolean): Long
    external fun destroy(handle: Long)
    external fun setParams(handle: Long, paramsJson: String)
    external fun disturb(handle: Long, amount: Float)
    external fun outputSize(handle: Long): Int
    external fun pushFrame(
        handle: Long, y: ByteBuffer, u: ByteBuffer, v: ByteBuffer,
        yRowStride: Int, uvRowStride: Int, uvPixelStride: Int,
        width: Int, height: Int, rotation: Int, mirror: Boolean,
        limitedRange: Boolean, timestampNs: Long, output: ByteBuffer,
    ): Boolean

    /** Scale an RGBA picture into the planes of an encoder input image. */
    external fun toYuv(
        picture: ByteBuffer, srcWidth: Int, srcHeight: Int,
        y: ByteBuffer, u: ByteBuffer, v: ByteBuffer,
        yRowStride: Int, yPixelStride: Int, uvRowStride: Int, uvPixelStride: Int,
        width: Int, height: Int,
    ): Boolean

    external fun frameStats(handle: Long): String
    external fun processAudio(handle: Long, buffer: ByteBuffer, length: Int)
}
