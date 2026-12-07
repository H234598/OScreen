package com.uscreen

import android.app.Activity
import android.app.Instrumentation
import android.graphics.ImageFormat
import android.media.Image
import android.media.ImageReader
import android.os.Bundle
import android.os.SystemClock
import java.net.InetAddress
import java.net.ServerSocket

internal enum class ReplayColor { GREEN, RED, BLUE }

internal val replayScenes = listOf(
    "green-primary" to ReplayColor.GREEN,
    "red-fallback" to ReplayColor.RED,
    "blue-virtual" to ReplayColor.BLUE,
    "green-return" to ReplayColor.GREEN,
)

class OScreenVideoProbe : Instrumentation() {
    private var viewport: String? = null

    override fun onCreate(arguments: Bundle?) {
        super.onCreate(arguments)
        viewport = arguments?.getString("viewport")
        start()
    }

    override fun onStart() {
        val result = Bundle()
        val code = try {
            check(BuildConfig.OSCREEN)
            val profile = viewport
            if (profile == null) {
                verifySourceChanges()
                result.putString("stream", "OSCREEN_RENDER_PASS green-red-blue-green 1920x1080")
            } else if (profile == "rendered") {
                result.putString("window_render", verifyWindowRendering(this))
            } else {
                result.putString("viewport", verifyViewport(this, profile))
            }
            Activity.RESULT_OK
        } catch (failure: Exception) {
            result.putString("failure", failure.stackTraceToString())
            Activity.RESULT_CANCELED
        }
        finish(code, result)
    }

    private fun verifySourceChanges() {
        val receiver = VideoReceiver()
        ImageReader.newInstance(1920, 1080, ImageFormat.YUV_420_888, 2).use { reader ->
            // Fixture peer lives inside this instrumented emulator. No USB,
            // forwarding, or host authentication code is exercised here.
            ServerSocket(8890, 1, InetAddress.getByName("127.0.0.1")).use { server ->
                try {
                    server.soTimeout = 12_000
                    receiver.setOutputSurface(reader.surface)
                    receiver.start()
                    server.accept().use { socket ->
                        for ((scene, chroma) in replayScenes) {
                            context.assets.open("$scene.packets").use {
                                it.copyTo(socket.getOutputStream())
                            }
                            expectScene(reader, scene, chroma)
                        }
                    }
                } finally {
                    receiver.stop()
                    receiver.onSurfaceDestroyed()
                }
            }
        }
    }

    private fun expectScene(reader: ImageReader, scene: String, chroma: ReplayColor) {
        val deadline = SystemClock.elapsedRealtime() + 8_000
        var observed = "no frames"
        while (SystemClock.elapsedRealtime() < deadline) {
            val image = reader.acquireLatestImage()
            if (image == null) {
                SystemClock.sleep(10)
                continue
            }
            image.use {
                check(it.width == 1920 && it.height == 1080)
                val y = sample(it, 0, 960, 540)
                val u = sample(it, 1, 960, 540)
                val v = sample(it, 2, 960, 540)
                val edge = sample(it, 0, 32, 540)
                observed = "center Y=$y U=$u V=$v, edge Y=$edge"
                // Physical input is pillarboxed, virtual input fills the frame.
                val matches = when (chroma) {
                    ReplayColor.GREEN -> y > 100 && u < 95 && v < 90 && edge < 25
                    ReplayColor.RED -> v - u > 60 && edge < 25
                    ReplayColor.BLUE -> u - v > 60 && edge > 25
                }
                if (matches) return
            }
        }
        error("Expected $scene at the decoder surface, last observation: $observed")
    }

    private fun sample(image: Image, plane: Int, x: Int, y: Int): Int {
        val p = image.planes[plane]
        val scale = if (plane == 0) 1 else 2
        return p.buffer.get(y / scale * p.rowStride + x / scale * p.pixelStride).toInt() and 255
    }
}
