package com.dspdispatch.relay.texts

/**
 * Android's limit on the SMS parts an app that isn't the phone's texting app sends: at most [most]
 * in any [windowMs], past which it holds each text behind an "Allow / Don't allow" prompt on the
 * phone (`SmsUsageMonitor`). A picture message isn't counted.
 */
data class SmsLimit(val most: Int, val windowMs: Long) {
    /**
     * Whether a text of [parts] parts would come too near the limit, [counted] parts handed since
     * [since]: it's kept [MARGIN_PARTS] short, Android's count being its own, not the app's to read.
     */
    fun crossedBy(counted: Int, parts: Int) = counted + parts > most - MARGIN_PARTS

    /**
     * From when the parts handed count for a text handed [at]: the window, and a [SLACK_SHARE]th of
     * it more, as Android stamps each part a moment after the app counts it, so keeps it a moment
     * longer.
     */
    fun since(at: Long) = at - windowMs - windowMs / SLACK_SHARE

    /**
     * Whether an automation fits alongside [recent] SMS, replies included. A multipart message is
     * indivisible: one longer than the minute's allowance goes alone, and only if the phone can
     * take it with the usual margin. No amount of waiting helps one beyond the phone's limit.
     */
    internal fun automation(parts: Int, recent: List<SmsParts>, at: Long): SmsDecision {
        if (crossedBy(0, parts)) return SmsDecision.TOO_LONG
        if (recent.any { it.automated && it.at > at - GAP_MS }) return SmsDecision.WAIT
        val minute = recent.filter { it.at > at - MINUTE_MS }.sumOf { it.parts }
        if (minute > 0 && minute + parts > AUTOMATED_PARTS) return SmsDecision.WAIT
        val counted = recent.filter { it.at >= since(at) }.sumOf { it.parts }
        return if (crossedBy(counted, parts)) SmsDecision.WAIT else SmsDecision.SEND
    }

    companion object {
        internal const val MINUTE_MS = 60_000L
        private const val GAP_MS = 4_000L
        private const val AUTOMATED_PARTS = 15

        /** Android's own where the phone doesn't say otherwise: `SmsUsageMonitor`'s defaults, 30 a minute. */
        val ANDROID = SmsLimit(30, 60_000L)

        /** The phone's settings of the limit, as `Settings.Global` names them. */
        const val MOST_SETTING = "sms_outgoing_check_max_count"
        const val WINDOW_SETTING = "sms_outgoing_check_interval_ms"

        private const val MARGIN_PARTS = 2
        private const val SLACK_SHARE = 30

        /**
         * The limit as the phone's [setting]s have it, each Android's own where the phone doesn't
         * say or won't let the app read it (null), or says nothing usable.
         */
        fun of(setting: (String) -> String?): SmsLimit = SmsLimit(
            setting(MOST_SETTING)?.toIntOrNull()?.takeIf { it > 0 } ?: ANDROID.most,
            setting(WINDOW_SETTING)?.toLongOrNull()?.takeIf { it > 0 } ?: ANDROID.windowMs,
        )
    }
}

/** What to do with one automated SMS in this outbox. */
internal enum class SmsDecision { SEND, WAIT, TOO_LONG }
