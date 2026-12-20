package com.dspdispatch.relay.texts

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class SmsLimitTest {
    @Test
    fun readsTheLimitThePhoneSets() {
        val settings = mapOf(SmsLimit.MOST_SETTING to "50", SmsLimit.WINDOW_SETTING to "600000")
        assertEquals(SmsLimit(50, 600_000), SmsLimit.of(settings::get))
    }

    @Test
    fun takesAndroidsOwnWhereThePhoneDoesntSay() {
        assertEquals(SmsLimit(30, 60_000), SmsLimit.of { null })
        assertEquals(SmsLimit.ANDROID, SmsLimit.of { "none" })
        assertEquals(SmsLimit.ANDROID, SmsLimit.of { "0" })
        assertEquals(SmsLimit.ANDROID.copy(most = 50), SmsLimit.of(mapOf(SmsLimit.MOST_SETTING to "50")::get))
    }

    @Test
    fun stopsTwoPartsShortOfTheLimit() {
        val limit = SmsLimit.ANDROID
        assertFalse(limit.crossedBy(27, 1))
        assertTrue(limit.crossedBy(28, 1))
        // A long text's parts all count.
        assertFalse(limit.crossedBy(25, 3))
        assertTrue(limit.crossedBy(25, 4))
        assertTrue(limit.crossedBy(0, 29))
    }

    @Test
    fun countsAThirtiethOfTheWindowPastIt() {
        assertEquals(AT - 62_000, SmsLimit.ANDROID.since(AT))
        assertEquals(AT - 31 * 60_000, SmsLimit(30, 30 * 60_000).since(AT))
    }

    @Test
    fun anIndivisibleMessageMustFitBothLimitsEvenWithAnEmptyWindow() {
        val limit = SmsLimit.ANDROID
        assertEquals(SmsDecision.TOO_LONG, limit.automation(16, emptyList(), AT))
        assertEquals(SmsDecision.TOO_LONG, SmsLimit(12, 60_000L).automation(11, emptyList(), AT))
        val reply = SmsParts("reply", 1, AT, 1)
        assertEquals(SmsDecision.WAIT, limit.automation(15, listOf(reply), AT + 59_999))
        assertEquals(SmsDecision.SEND, limit.automation(15, listOf(reply), AT + 60_000))
        val long = SmsParts("long", 1, AT + 60_000, 15, automated = true)
        assertEquals(SmsDecision.WAIT, limit.automation(1, listOf(long), AT + 119_999))
        assertEquals(SmsDecision.SEND, limit.automation(1, listOf(long), AT + 120_000))
    }

    @Test
    fun pacesMixedSchedulesAcrossRollingMinutesWithoutStalling() {
        for (employees in listOf(80, 200, 500)) {
            val history = mutableListOf<SmsParts>()
            var now = AT
            repeat(employees) { index ->
                val parts = 1 + index % 3
                // Each next schedule is offered immediately, then every simulated second.
                val previous = now
                now = (previous..previous + 60_000 step 1_000).first {
                    SmsLimit.ANDROID.automation(parts, history, it) == SmsDecision.SEND
                }
                if (index > 0) assertTrue(now - previous >= 4_000)
                history += SmsParts("schedule_$index", 1, now, parts, automated = true)
                assertTrue(history.filter { it.at > now - 60_000 }.sumOf { it.parts } <= 15)
            }
            assertTrue(now - AT < employees * 10_000L)
        }
    }

    private companion object {
        const val AT = 1_793_041_515_000L
    }
}
