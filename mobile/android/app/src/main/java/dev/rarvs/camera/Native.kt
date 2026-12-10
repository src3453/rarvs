package dev.rarvs.camera

import java.nio.ByteBuffer

/** JNI functions of crates/rarvs-mobile. All buffers must be direct. */
object Native {
    init {
        System.loadLibrary("rarvs_mobile")
    }

    external fun defaultParams(): String
    external fun create(paramsJson: String): Long
    external fun destroy(handle: Long)
    external fun setParams(handle: Long, paramsJson: String)
    external fun disturb(handle: Long, amount: Float)
    external fun outputSize(handle: Long): Int
    external fun pushFrame(
        handle: Long, y: ByteBuffer, u: ByteBuffer, v: ByteBuffer,
        yRowStride: Int, uvRowStride: Int, uvPixelStride: Int,
        width: Int, height: Int, rotation: Int, mirror: Boolean,
        timestampNs: Long, output: ByteBuffer,
    ): Boolean

    external fun frameStats(handle: Long): String
    external fun processAudio(handle: Long, buffer: ByteBuffer, length: Int)
}
