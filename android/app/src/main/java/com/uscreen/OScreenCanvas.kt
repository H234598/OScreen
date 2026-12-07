package com.uscreen

internal object OScreenCanvas {
    const val WIDTH = 1920
    const val HEIGHT = 1080

    data class Size(val width: Int, val height: Int)

    fun fit(width: Int, height: Int): Size = Size(width, height)
}
