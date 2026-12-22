package com.dspdispatch.relay.pairing

import java.net.URI
import java.net.URLDecoder
import java.net.URLEncoder

/**
 * What a DSP's pairing QR code holds, `dispatch-phone:pair?site=<address>&code=<code>`: the DSP's
 * address, and the one-time code that pairs a phone with it.
 */
data class PairingLink(val site: String, val code: String) {
    /** The DSP's address as a person reads it, its host alone: `bh.dspdispatch.com`. */
    val address: String get() = runCatching { URI(site).host }.getOrNull() ?: site

    /** The link as a QR code holds it, which [parse] reads back. */
    val text get() = "${PREFIX}site=${encode(site)}&code=${encode(code)}"

    companion object {
        const val SCHEME = "dispatch-phone"
        private const val PREFIX = "$SCHEME:pair?"

        /** The link [text] holds, or null when it isn't one. */
        fun parse(text: String): PairingLink? {
            if (!text.startsWith(PREFIX)) return null
            val fields = text.removePrefix(PREFIX).split('&').mapNotNull { field ->
                val (name, value) = field.split('=', limit = 2).takeIf { it.size == 2 } ?: return@mapNotNull null
                name to runCatching { URLDecoder.decode(value, Charsets.UTF_8.name()) }.getOrNull()
            }.toMap()
            val site = fields["site"]?.takeIf { it.isNotBlank() } ?: return null
            val code = fields["code"]?.takeIf { it.isNotBlank() } ?: return null
            return PairingLink(site, code)
        }

        private fun encode(value: String) = URLEncoder.encode(value, Charsets.UTF_8.name())
    }
}
