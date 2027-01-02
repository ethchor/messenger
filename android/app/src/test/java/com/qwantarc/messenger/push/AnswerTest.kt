package com.qwantarc.messenger.push

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/** Who the page about notifications asks: everyone who hasn't answered it themselves, and nobody twice. */
class AnswerTest {
    @Test
    fun `someone new is asked`() = assertFalse(Answer().isFinal)

    @Test
    fun `a yes to Google is the end of it`() = assertTrue(Answer(enabled = true, toGoogle = true).isFinal)

    @Test
    fun `not now is a no`() = assertTrue(Answer(enabled = false, saidNo = true).isFinal)

    @Test
    fun `so is the switch in Settings, also when it was turned off before saidNo was kept`() {
        assertTrue(Answer(enabled = false, saidNo = true, toGoogle = true).isFinal)
        assertTrue(Answer(enabled = false, toGoogle = true).isFinal)
        assertTrue(Answer(enabled = false, toGoogle = false).isFinal)
    }

    /** Versions up to 499690 kept Back, and Android's own no, as if they had said "Not now". */
    @Test
    fun `a no that may not have been theirs is asked about once more`() {
        assertFalse(Answer(enabled = false).isFinal)
        assertTrue(Answer(enabled = false, saidNo = true).isFinal)
    }

    /** Version 499475, the first on Google Play, could only use an app such as ntfy. */
    @Test
    fun `a yes from before Google was an option is asked about`() {
        assertFalse(Answer(enabled = true).isFinal)
        assertFalse(Answer(enabled = true, toGoogle = false).isFinal)
    }

    @Test
    fun `with nothing else to offer, a yes is enough`() = assertTrue(Answer(enabled = true, hasGoogle = false).isFinal)

    @Test
    fun `whoever has a service already isn't asked`() {
        assertTrue(Answer(hasService = true).isFinal)
        assertTrue(Answer(enabled = false, hasService = true).isFinal)
    }
}

/** What an app can tell of Android's question: whether it's allowed, and whether it was told no exactly once. */
class AndroidSaidTest {
    private fun said(allowed: Boolean = false, before: Boolean = false, after: Boolean = false, tookMs: Long = 3_000, again: Boolean = false) =
        AndroidSaid.of(allowed, before, after, tookMs, again)

    @Test
    fun `a yes is a yes`() {
        assertEquals(AndroidSaid.Yes, said(allowed = true))
        assertEquals(AndroidSaid.Yes, said(allowed = true, before = true, tookMs = 200))
    }

    @Test
    fun `the first no and the second are theirs, however fast`() {
        assertEquals(AndroidSaid.No, said(before = false, after = true))
        assertEquals(AndroidSaid.No, said(before = true, after = false))
        assertEquals(AndroidSaid.No, said(before = false, after = true, tookMs = 200))
    }

    @Test
    fun `Back is no answer, to either question`() {
        assertEquals(AndroidSaid.Nothing, said())
        assertEquals(AndroidSaid.Nothing, said(before = true, after = true))
    }

    @Test
    fun `a no at once is Android's own`() = assertEquals(AndroidSaid.NoByItself, said(tookMs = 400))

    /** On a phone so slow that Android's own no looks like Back, the page's button still leads somewhere. */
    @Test
    fun `nothing twice in a row opens Android's settings`() = assertEquals(AndroidSaid.NoByItself, said(again = true))
}
