package com.uscreen

import org.junit.Assert.assertEquals
import org.junit.Test

class OScreenCanvasTest {
    @Test
    fun fitsDifferentTabletsWithoutChangingTheStreamAspectRatio() {
        assertEquals(OScreenCanvas.Size(1920, 1080), OScreenCanvas.fit(1920, 1080))
        assertEquals(OScreenCanvas.Size(2560, 1440), OScreenCanvas.fit(2560, 1600))
        assertEquals(OScreenCanvas.Size(1200, 675), OScreenCanvas.fit(1200, 1920))
        assertEquals(OScreenCanvas.Size(1920, 1080), OScreenCanvas.fit(2560, 1080))
        assertEquals(OScreenCanvas.Size(0, 0), OScreenCanvas.fit(0, 1080))
    }

    @Test
    fun theDecoderCanvasIsIndependentOfTheTabletDimensions() {
        assertEquals(1920, OScreenCanvas.WIDTH)
        assertEquals(1080, OScreenCanvas.HEIGHT)
    }
}
