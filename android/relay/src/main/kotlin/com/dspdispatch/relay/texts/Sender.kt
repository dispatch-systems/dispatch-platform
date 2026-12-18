package com.dspdispatch.relay.texts

import com.dspdispatch.relay.connection.Unexpected
import com.dspdispatch.relay.connection.backoff
import com.dspdispatch.relay.dispatch.Dispatch
import com.dspdispatch.relay.dispatch.OutgoingText
import com.dspdispatch.relay.dispatch.Outbox
import com.dspdispatch.relay.dispatch.OutgoingGif
import com.dspdispatch.relay.dispatch.Refusal
import com.dspdispatch.relay.pairing.Paired
import java.io.File
import java.io.IOException
import kotlin.coroutines.cancellation.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeoutOrNull

/**
 * Sends the texts Dispatch has for the phone from its own number, each attempt once: kept as
 * started before anything of it goes, a picture message's files fetched first into [folder], from
 * Dispatch, or a GIF from KLIPY ([gifs]) at the largest size the carrier takes. While
 * [mmsWhenBusy], a manual text that would cross Android's SMS limit goes as a picture message
 * instead, or fails where the carrier takes none. Automated SMS wait for room in a later outbox.
 * One past its time to start ([OutgoingText.expires]) fails, never handed to Android, as does one
 * failing in a way nothing expected, told to [unexpected].
 */
class Sender(
    private val dispatch: Dispatch,
    private val sends: Sends,
    private val own: OwnRows,
    private val radio: Radio,
    private val message: PictureMessage,
    private val gifs: Gifs,
    private val statuses: Statuses,
    private val folder: File,
    private val mmsWhenBusy: () -> Boolean,
    private val unexpected: Unexpected,
    private val now: () -> Long = System::currentTimeMillis,
) {
    private val answers = Channel<Pair<Paired, Outbox>>(Channel.CONFLATED)

    // The attempts whose files couldn't be fetched, each with how many times in a row and when to
    // try again. Only the sender's own coroutine touches it.
    private val retries = mutableMapOf<Pair<String, Long>, Retry>()

    /** Held while an answer's texts are sent, and while the app's update replaces it ([hold]). */
    private val gate = Mutex()

    /** How many times Android has said more of a send, to wake [hold]. */
    private val answered = MutableStateFlow(0)

    /**
     * Takes [outbox], Dispatch's answer to [paired]'s wait, and returns once it's worth waiting
     * again: at once when it holds nothing. A text stays in each answer until Dispatch hears how
     * it went, so else once Dispatch heard how one went, or after a moment, for any new one.
     */
    suspend fun take(paired: Paired, outbox: Outbox) {
        if (outbox.texts.isEmpty()) return
        val told = statuses.told.value
        answers.send(paired to outbox)
        withTimeoutOrNull(HOLD_MS) { statuses.told.first { it != told } }
    }

    /** Sends the texts of each answer [paired] takes, with its [key], until the coroutine is cancelled. */
    suspend fun run(paired: Paired, key: String) {
        for ((from, outbox) in answers) {
            // An answer to an earlier pairing, whose texts Dispatch failed as it removed the phone.
            if (from == paired) send(paired, key, outbox)
        }
    }

    /** Keeps what Android said of a part of a send, done with its picture message's file. */
    suspend fun heard(heard: Heard) {
        sends.heard(heard)
        if (heard.event == Event.SENT) File(folder, pduName(heard.id, heard.attempt)).delete()
        answered.value++
        statuses.more()
    }

    /**
     * Holds sending back, once no text is mid-send, until [release]d: none being handed to Android,
     * and none it took in the last [RESULT_WAIT_MS] without saying yet whether it went, as a picture
     * message whose file Android may still be reading from the app. For the app to be replaced.
     */
    suspend fun hold() {
        while (true) {
            val last = answered.value
            gate.lock(UPDATE)
            val wait = unanswered() ?: return
            gate.unlock(UPDATE)
            withTimeoutOrNull(wait) { answered.first { it != last } }
        }
    }

    /** Lets sending go on, if [hold] held it back. */
    fun release() {
        if (gate.holdsLock(UPDATE)) gate.unlock(UPDATE)
    }

    /**
     * How long until the last text Android took in the last [RESULT_WAIT_MS] without saying yet
     * whether it went is no longer waited on; null if none is.
     */
    internal suspend fun unanswered(): Long? {
        val since = now() - RESULT_WAIT_MS
        return sends.unanswered(now() + 1).mapNotNull(Send::handed).filter { it > since }.maxOrNull()?.let { it - since }
    }

    /**
     * Sends each text of [outbox] that wasn't yet, settling those Android never said more of. A
     * text whose file couldn't be fetched goes with a later answer, after a growing pause of its
     * own, the others going on; it fails once its files couldn't be fetched [MOST_FETCHES] times.
     */
    internal suspend fun send(paired: Paired, key: String, outbox: Outbox) = withContext(Dispatchers.IO) {
        gate.withLock { sendEach(paired, key, outbox) }
    }

    private suspend fun sendEach(paired: Paired, key: String, outbox: Outbox) {
        try {
            val at = now()
            // The process may have stopped between the radio call and recording when it returned.
            sends.stampSms(at)
            expire(at)
            sends.forget(at - KEEP_MS, at - DELIVERY_WAIT_MS)
            retries.keys.retainAll(outbox.texts.map { it.id to it.attempt }.toSet())
            for (text in outbox.texts.sortedBy { it.automated }) {
                val attempt = text.id to text.attempt
                val retry = retries[attempt]
                if (retry != null && now() < retry.at) continue
                val send = sends.start(Send.of(text, at))
                if (send.handed != null || send.outcome != null) continue
                try {
                    sendText(paired, key, text, send)
                    retries -= attempt
                } catch (_: IOException) {
                    unfetched(send, retry)
                } catch (_: Refusal) {
                    unfetched(send, retry)
                } catch (cancelled: CancellationException) {
                    throw cancelled
                } catch (error: Exception) {
                    // It fails alone, the others going on: Dispatch hears so, rather than hand it again
                    // with each answer.
                    unexpected.happened("Sending a text", error)
                    retries -= attempt
                    sends.failed(send, Failure.NOT_SENT, now())
                } finally {
                    // The write before handing a text may itself take seconds. Count from the radio.
                    if (!send.mms) sends.stampSms(now())
                }
            }
        } finally {
            statuses.more()
        }
    }

    /**
     * [send]'s files couldn't be fetched, again after [last]: tried again after a growing pause, or
     * failed once tried [MOST_FETCHES] times.
     */
    private suspend fun unfetched(send: Send, last: Retry?) {
        val retry = Retry.after(last, now())
        if (retry.failures < MOST_FETCHES) {
            retries[send.id to send.attempt] = retry
            return
        }
        retries -= send.id to send.attempt
        sends.failed(send, Failure.FILE_UNAVAILABLE, now())
    }

    /**
     * Settles each send Android took over [RESULT_WAIT_MS] before [at] and never said all of: sent
     * when Android's own word says it went ([OwnRows.sent]), else failed.
     */
    private suspend fun expire(at: Long) {
        for (send in sends.unanswered(at - RESULT_WAIT_MS)) {
            sends.expired(send, own.sent(send), at)
            File(folder, pduName(send.id, send.attempt)).delete()
        }
    }

    private suspend fun sendText(paired: Paired, key: String, text: OutgoingText, send: Send) {
        if (expired(text, send)) return
        if (text.automated && sends.slowed(now() - COOLDOWN_MS)) return
        if (!radio.allowed()) return sends.failed(send, Failure.NOT_ALLOWED, now())
        val line = telephony { radio.line(paired.number, paired.subscription) }.getOrElse { return notSent(send) }
        if (text.files.isEmpty() && text.gif == null) {
            val parts = telephony { line.divide(send.body) }.getOrElse { return notSent(send) }
            val size = parts.texts.size
            if (text.automated) {
                val limit = radio.smsLimit()
                val at = now()
                val recent = sends.recentSms(minOf(limit.since(at), at - SmsLimit.MINUTE_MS))
                when (limit.automation(size, recent, at)) {
                    SmsDecision.WAIT -> return
                    SmsDecision.TOO_LONG -> return sends.failed(send, Failure.SMS_TOO_LONG, now())
                    SmsDecision.SEND -> Unit
                }
            }
            if (text.automated || !busy(size)) {
                hand(text, send, size, parts.joined, mms = false) { line.sms(send, parts) }
                return
            }
        }
        val limits = mmsLimits(line, send) ?: return
        sendMms(paired, key, line, limits, text, send)
    }

    /**
     * Whether a text of [parts] parts goes as a picture message: while [mmsWhenBusy], once its parts
     * would cross Android's SMS limit.
     */
    private suspend fun busy(parts: Int): Boolean {
        if (!mmsWhenBusy()) return false
        val limit = radio.smsLimit()
        return limit.crossedBy(sends.smsParts(limit.since(now())), parts)
    }

    /**
     * What the carrier of [line] takes of a picture message; null, [send] failed, when it takes none
     * or Android couldn't say.
     */
    private suspend fun mmsLimits(line: Line, send: Send): MmsLimits? {
        val limits = telephony { line.mmsLimits() }.getOrElse { return null.also { notSent(send) } }
        return limits ?: null.also { sends.failed(send, Failure.MMS_OFF, now()) }
    }

    /** Sends [text] as a picture message on [line], within the carrier's [limits]. */
    private suspend fun sendMms(paired: Paired, key: String, line: Line, limits: MmsLimits, text: OutgoingText, send: Send) {
        val pdu = compose(paired, key, limits, text, send) ?: return
        if (!hand(text, send, 1, joined = false, mms = true) { line.mms(send, pdu) }) pdu.delete()
    }

    /** Whether [text] is past its time to start, by the phone's clock: [send] failed if so. */
    private suspend fun expired(text: OutgoingText, send: Send): Boolean {
        val expires = text.expires ?: return false
        if (now() <= expires) return false
        sends.failed(send, Failure.EXPIRED, now())
        return true
    }

    /**
     * What [ask] of Android's telephony answers: it may fail as it's asked, as a phone's picture
     * message service while it's away, which fails that text and leaves the others to go.
     */
    private inline fun <T> telephony(ask: () -> T): Result<T> = try {
        Result.success(ask())
    } catch (failed: RuntimeException) {
        Result.failure(failed)
    }

    private suspend fun notSent(send: Send) = sends.failed(send, Failure.NOT_SENT, now())

    /**
     * Hands [send], of [text], to Android in [parts] parts, [joined] as one message or not, as a
     * picture message if [mms], by [go], kept as handed first, so it's never sent twice; answers
     * whether Android took it. Never once [text] is past its time, as it may be once kept so: all
     * else it waited on, its files fetched and the phone's database written, may take a while.
     */
    private suspend fun hand(text: OutgoingText, send: Send, parts: Int, joined: Boolean, mms: Boolean, go: () -> Unit): Boolean {
        sends.handed(send, parts, joined, now(), mms, text.automated)
        if (expired(text, send)) return false
        return try {
            go()
            true
        } catch (_: RuntimeException) {
            // Android refused it as it was handed, as a number it can't send to, so it never went.
            sends.failed(send, Failure.NOT_SENT, now())
            false
        }
    }

    /**
     * The file of [text]'s picture message, its files fetched from Dispatch first and its pictures
     * scaled to the carrier's [limits], or its GIF fetched from KLIPY; null when it failed.
     */
    private suspend fun compose(paired: Paired, key: String, limits: MmsLimits, text: OutgoingText, send: Send): File? {
        folder.mkdirs()
        val fetched = text.files.indices.map { File(folder, "${send.id}-${send.attempt}-$it") }
        val gif = File(folder, "${send.id}-${send.attempt}-gif")
        try {
            for ((file, into) in text.files.zip(fetched)) {
                try {
                    dispatch.download(paired.site, key, file.id, into)
                } catch (refusal: Refusal) {
                    if (refusal.code != Refusal.FILE_NOT_FOUND) throw refusal
                    return null.also { sends.failed(send, Failure.FILE_GONE, now()) }
                }
            }
            val at = now()
            val transaction = "T${at.toString(HEX)}"
            val attachments = text.files.zip(fetched) { file, into -> Attachment(file.name, file.mime, into) } +
                listOfNotNull(text.gif?.let { fetch(it, send, limits, gif, transaction, at) ?: return null })
            val bytes = try {
                message.compose(send.number, send.body, attachments, limits, transaction, at / MS_PER_SECOND)
            } catch (_: OutOfMemoryError) {
                // A picture too large for what memory the phone has to scale it.
                null
            } ?: return null.also { sends.failed(send, Failure.TOO_LARGE, now()) }
            return File(folder, pduName(send.id, send.attempt)).apply { writeBytes(bytes) }
        } finally {
            fetched.forEach(File::delete)
            gif.delete()
        }
    }

    /**
     * [gif] fetched into [into] at the largest of its sizes [send]'s picture message has room for
     * within the carrier's [limits], to go whole; null, [send] failed, when none fits or KLIPY no
     * longer has it.
     */
    private suspend fun fetch(gif: OutgoingGif, send: Send, limits: MmsLimits, into: File, transaction: String, at: Long): Attachment? {
        val room = message.room(send.number, send.body, gif.name, GIF, limits, transaction, at / MS_PER_SECOND)
        val version = pick(gif.versions, room, limits.picture) ?: return null.also { sends.failed(send, Failure.TOO_LARGE, now()) }
        val fits = try {
            gifs.download(version.url, into, room)
        } catch (_: Gone) {
            return null.also { sends.failed(send, Failure.FILE_GONE, now()) }
        }
        if (!fits) return null.also { sends.failed(send, Failure.TOO_LARGE, now()) }
        return Attachment(gif.name, GIF, into, whole = true)
    }

    /** When to fetch an attempt's files again, after [failures] tries in a row failed. */
    private class Retry(val failures: Int, val at: Long) {
        companion object {
            /** The retry after another failure, at [now], following [last]. */
            fun after(last: Retry?, now: Long): Retry {
                val failures = (last?.failures ?: 0) + 1
                return Retry(failures, now + backoff(failures))
            }
        }
    }

    private companion object {
        /** The owner of [gate] while the app's update holds sending back. */
        val UPDATE = Any()

        /** How long an answer holding only texts under way waits before the next. */
        const val HOLD_MS = 5_000L

        /** A radio failure gives the phone a minute to recover before the next automated text. */
        const val COOLDOWN_MS = 60_000L

        /** How many times in a row a text's files may fail to be fetched before it fails. */
        const val MOST_FETCHES = 5

        /** How long a send is kept: its text's row may be read as long as the inbox looks back. */
        const val KEEP_MS = Inbox.LOOK_BACK_MS + RESULT_WAIT_MS

        const val MS_PER_SECOND = 1_000L
        const val HEX = 16
        const val GIF = "image/gif"

        fun pduName(id: String, attempt: Long) = "$id-$attempt.pdu"
    }
}
