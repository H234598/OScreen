package com.uscreen

internal object OScreenCanvas {
    const val WIDTH = 1920
    const val HEIGHT = 1080

    data class Size(val width: Int, val height: Int)

    fun fit(width: Int, height: Int): Size {
        if (width <= 0 || height <= 0) return Size(0, 0)
        val heightAtFullWidth = width.toLong() * HEIGHT / WIDTH
        val widthAtFullHeight = height.toLong() * WIDTH / HEIGHT
        return if (heightAtFullWidth <= height) {
            Size(width, heightAtFullWidth.toInt().coerceAtLeast(1))
        } else {
            Size(widthAtFullHeight.toInt().coerceAtLeast(1), height)
        }
    }
}
