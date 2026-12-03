package com.aegislan.app

import com.aegislan.app.ui.theme.containsBengali
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * Pure-function tests for the Shelf Bengali detection (SHELF-V5.md §8.3):
 * the ShelfText wrapper switches a run to Hind Siliguri iff the string
 * contains a codepoint in the Bengali block U+0980–U+09FE.
 */
class ShelfTextTest {

    @Test
    fun bengaliFolderNameIsDetected() {
        // "পরিবারের ছবি" — the sample Bengali folder from the Shelf pack.
        assertTrue(containsBengali("পরিবারের ছবি"))
    }

    @Test
    fun bengaliFileNameIsDetected() {
        // "ঢাকা সফর ২০২৬.mp4" — Bengali digits are in-block too.
        assertTrue(containsBengali("ঢাকা সফর ২০২৬.mp4"))
    }

    @Test
    fun latinTextIsNotBengali() {
        assertFalse(containsBengali("Family Photos"))
        assertFalse(containsBengali("IMG_2041.jpg"))
        assertFalse(containsBengali(""))
    }

    @Test
    fun mixedRunsAreDetected() {
        assertTrue(containsBengali("Trip to ঢাকা 2026"))
    }

    @Test
    fun blockBoundariesAreExact() {
        assertTrue(containsBengali("\u0980")) // first Bengali codepoint
        assertTrue(containsBengali("\u09FE")) // last Bengali codepoint
        assertFalse(containsBengali("\u097F")) // Devanagari, just below
        assertFalse(containsBengali("\u0A00")) // Gurmukhi, just above
    }
}
