package com.uscreen

import android.app.Instrumentation
import android.content.Intent
import android.graphics.Rect
import android.os.SystemClock
import android.view.SurfaceView
import android.view.View
import android.view.ViewGroup
import kotlin.math.abs

private data class Viewport(val windowWidth: Int, val windowHeight: Int,
                            val surfaceWidth: Int, val surfaceHeight: Int)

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
        "tablet" -> Viewport(1200, 900, 1200, 675)
        "wide" -> Viewport(1600, 720, 1280, 720)
        else -> error("Unknown viewport profile $profile")
    }
    val intent = Intent(instrumentation.targetContext, MainActivity::class.java)
        .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
    val activity = instrumentation.startActivitySync(intent) as MainActivity
    try {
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
            if (layout != null && layout.matches(expected)) {
                return "OSCREEN_VIEWPORT_PASS $profile window=${layout.window.width()}x${layout.window.height()} " +
                    "surface=${layout.surface.width()}x${layout.surface.height()} centered"
            }
            SystemClock.sleep(30)
        }
        error("Expected $profile viewport $expected, last observed $observed")
    } finally {
        instrumentation.runOnMainSync { activity.finish() }
        instrumentation.waitForIdleSync()
    }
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
