package com.uscreen

import android.app.Instrumentation
import android.content.Intent
import android.graphics.Color
import android.graphics.Rect
import android.os.SystemClock
import android.util.Log
import android.view.SurfaceView
import android.view.View
import android.view.ViewGroup
import okhttp3.WebSocket
import okhttp3.WebSocketListener
import okhttp3.mockwebserver.MockResponse
import okhttp3.mockwebserver.MockWebServer
import org.json.JSONObject
import java.io.DataInputStream
import java.net.InetAddress
import java.net.ServerSocket
import java.net.Socket
import java.security.SecureRandom
import kotlin.math.abs

private data class Viewport(val windowWidth: Int, val windowHeight: Int,
                            val surfaceWidth: Int, val surfaceHeight: Int)
private val tabletViewport = Viewport(1200, 900, 1200, 675)
private const val windowProbeTag = "OScreenWindowProbe"

private data class Layout(val window: Rect, val surface: Rect) {
    fun matches(expected: Viewport): Boolean =
        window.width() == expected.windowWidth && window.height() == expected.windowHeight &&
            surface.width() == expected.surfaceWidth && surface.height() == expected.surfaceHeight &&
            window.contains(surface) && abs((surface.left - window.left) - (window.right - surface.right)) <= 1 &&
            abs((surface.top - window.top) - (window.bottom - surface.bottom)) <= 1
}

internal fun verifyViewport(instrumentation: Instrumentation, profile: String): String {
    // Independent expectations for the two display profiles configured by CI.
    val expected = when (profile) {
        "tablet" -> tabletViewport
        "wide" -> Viewport(1600, 720, 1280, 720)
        else -> error("Unknown viewport profile $profile")
    }
    return withDisplayActivity(instrumentation) { activity ->
        val layout = awaitLayout(instrumentation, activity, expected)
        "OSCREEN_VIEWPORT_PASS $profile window=${layout.window.width()}x${layout.window.height()} " +
            "surface=${layout.surface.width()}x${layout.surface.height()} centered"
    }
}

internal fun verifyWindowRendering(instrumentation: Instrumentation): String {
    // Test-owned peers on emulator loopback only. No ADB forwarding or device
    // authorization is involved. The app uses its normal startup protocol.
    val loopback = InetAddress.getByName("127.0.0.1")
    val token = ByteArray(32).also { SecureRandom().nextBytes(it) }
        .joinToString("") { "%02x".format(it.toInt() and 255) }
    MockWebServer().use { control ->
        control.enqueue(MockResponse().withWebSocketUpgrade(object : WebSocketListener() {
            private var greeted = false

            override fun onMessage(webSocket: WebSocket, text: String) {
                if (greeted) return
                val message = JSONObject(text)
                if (message.optString("type") != "auth" || message.optString("token") != token) {
                    webSocket.close(1008, "Unexpected test client")
                    return
                }
                greeted = true
                webSocket.send("""{"pen_only":false,"codec":"h264"}""")
            }

            override fun onClosing(webSocket: WebSocket, code: Int, reason: String) {
                webSocket.close(code, null)
            }
        }))
        control.start(loopback, 8891)
        ServerSocket(VideoReceiver.PORT, 1, loopback).use { video ->
            video.soTimeout = 12_000
            val monitor = instrumentation.addMonitor(MainActivity::class.java.name, null, false)
            try {
                instrumentation.targetContext.startActivity(displayIntent(instrumentation).putExtra("token", token))
                video.accept().use { socket ->
                    socket.soTimeout = 5_000
                    val received = ByteArray(token.length)
                    DataInputStream(socket.getInputStream()).readFully(received)
                    check(received.contentEquals(token.toByteArray(Charsets.US_ASCII)))
                    // Send the first frame before waiting for the UI, which
                    // can stay busy showing "Waiting for the host" until video arrives.
                    val (first, firstColor) = replayScenes.first()
                    sendScene(instrumentation, socket, first)
                    val activity = instrumentation.waitForMonitorWithTimeout(monitor, 10_000) as? MainActivity
                        ?: error("OScreen activity did not start")
                    val layout = awaitLayout(instrumentation, activity, tabletViewport)
                    expectCompositedFrame(instrumentation, layout, first, firstColor)
                    for ((asset, color) in replayScenes.drop(1)) {
                        sendScene(instrumentation, socket, asset)
                        expectCompositedFrame(instrumentation, layout, asset, color)
                    }
                }
            } finally {
                monitor.lastActivity?.let { activity -> instrumentation.runOnMainSync { activity.finish() } }
                instrumentation.removeMonitor(monitor)
            }
        }
    }
    return "OSCREEN_WINDOW_RENDER_PASS green-red-blue-green window=1200x900 surface=1200x675"
}

private fun sendScene(instrumentation: Instrumentation, socket: Socket, asset: String) {
    val size = instrumentation.context.assets.open("$asset.packets").use {
        it.copyTo(socket.getOutputStream())
    }
    Log.i(windowProbeTag, "Sent $asset ($size bytes)")
}

private fun expectCompositedFrame(instrumentation: Instrumentation, layout: Layout,
                                  asset: String, color: ReplayColor) {
    val expected = color.name.lowercase()
    val window = layout.window
    val surface = layout.surface
    val deadline = SystemClock.elapsedRealtime() + 8_000
    var observed = "no screenshot"
    while (SystemClock.elapsedRealtime() < deadline) {
        val screenshot = instrumentation.uiAutomation.takeScreenshot()
        if (screenshot != null) {
            try {
                check(window.left == 0 && window.top == 0 &&
                    screenshot.width == window.width() && screenshot.height == window.height())
                val center = hue(screenshot.getPixel(surface.centerX(), surface.centerY()))
                val side = hue(screenshot.getPixel(surface.left + surface.width() / 16, surface.centerY()))
                val top = hue(screenshot.getPixel(surface.centerX(), (window.top + surface.top) / 2))
                val bottom = hue(screenshot.getPixel(surface.centerX(), (window.bottom + surface.bottom) / 2))
                observed = "center=$center side=$side top=$top bottom=$bottom"
                if (center == expected && side == (if (expected == "blue") "blue" else "black") &&
                    top == "black" && bottom == "black") {
                    Log.i(windowProbeTag, "Observed $asset in the composited window")
                    return
                }
            } finally {
                screenshot.recycle()
            }
        }
        SystemClock.sleep(80)
    }
    error("Expected $asset ($expected) in the app screenshot, last observed $observed")
}

private fun hue(pixel: Int): String {
    val r = Color.red(pixel)
    val g = Color.green(pixel)
    val b = Color.blue(pixel)
    return when {
        maxOf(r, g, b) < 40 -> "black"
        r > 140 && r > 2 * maxOf(g, b) -> "red"
        g > 140 && g > 2 * maxOf(r, b) -> "green"
        b > 80 && b > 2 * maxOf(r, g) -> "blue"
        else -> "other($r,$g,$b)"
    }
}

private fun displayIntent(instrumentation: Instrumentation): Intent =
    Intent(instrumentation.targetContext, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)

private fun <T> withDisplayActivity(instrumentation: Instrumentation, probe: (MainActivity) -> T): T {
    val activity = instrumentation.startActivitySync(displayIntent(instrumentation)) as MainActivity
    try {
        return probe(activity)
    } finally {
        instrumentation.runOnMainSync { activity.finish() }
        instrumentation.waitForIdleSync()
    }
}

private fun awaitLayout(instrumentation: Instrumentation, activity: MainActivity, expected: Viewport): Layout {
    val deadline = SystemClock.elapsedRealtime() + 10_000
    var observed: Layout? = null
    while (SystemClock.elapsedRealtime() < deadline) {
        instrumentation.runOnMainSync {
            val content = activity.findViewById<View>(android.R.id.content)
            val surface = content?.findSurface()
            if (content != null && surface != null && activity.hasWindowFocus() &&
                content.isLaidOut && surface.isLaidOut && surface.holder.surface.isValid) {
                observed = Layout(content.boundsInWindow(), surface.boundsInWindow())
            }
        }
        val layout = observed
        if (layout != null && layout.matches(expected)) return layout
        SystemClock.sleep(30)
    }
    error("Expected viewport $expected, last observed $observed")
}

private fun View.findSurface(): SurfaceView? {
    if (this is SurfaceView) return this
    if (this is ViewGroup) {
        for (i in 0 until childCount) getChildAt(i).findSurface()?.let { return it }
    }
    return null
}

private fun View.boundsInWindow(): Rect {
    val position = IntArray(2)
    getLocationInWindow(position)
    return Rect(position[0], position[1], position[0] + width, position[1] + height)
}
