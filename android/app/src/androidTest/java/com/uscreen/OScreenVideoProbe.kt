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

class OScreenVideoProbe : Instrumentation() {
    override fun onCreate(arguments: Bundle?) {
        super.onCreate(arguments)
        start()
    }

    override fun onStart() {
        val result = Bundle()
        val code = try {
            check(BuildConfig.OSCREEN)
            verifySourceChanges()
            result.putString("stream", "OSCREEN_RENDER_PASS red-blue-red 1920x1080")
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
                        for (scene in listOf("red-physical", "blue-virtual", "red-return")) {
                            context.assets.open("$scene.packets").use {
                                it.copyTo(socket.getOutputStream())
                            }
                            expectScene(reader, scene, red = scene != "blue-virtual")
                        }
                    }
                } finally {
                    receiver.stop()
                    receiver.onSurfaceDestroyed()
                }
            }
        }
    }

    private fun expectScene(reader: ImageReader, scene: String, red: Boolean) {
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
                val u = sample(it, 1, 960, 540)
                val v = sample(it, 2, 960, 540)
                val edge = sample(it, 0, 32, 540)
                observed = "center U=$u V=$v, edge Y=$edge"
                // Physical input is pillarboxed, virtual input fills the frame.
                val matches = if (red) v - u > 60 && edge < 25
                    else u - v > 60 && edge > 25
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
