// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

package custom.updater.release

import java.util.Locale

@JvmInline
value class StockHost private constructor(val value: String) : Comparable<StockHost> {
    override fun compareTo(other: StockHost): Int = value.compareTo(other.value)

    override fun toString(): String = value

    companion object {
        fun parse(raw: String): StockHost? {
            val trimmed = raw.trim().lowercase(Locale.ROOT)
            if (isIpv6Literal(trimmed)) return StockHost(trimmed)
            val normalized = trimmed.removeSuffix(".")
            return normalized.takeIf(::isValidDomainOrIpv4)?.let(::StockHost)
        }

        fun parseList(raw: Iterable<String>): List<StockHost> =
            raw.mapNotNull(::parse).distinct().sorted()

        private fun isIpv6Literal(host: String): Boolean {
            if (!host.startsWith('[') || !host.endsWith(']')) return false
            val ipv6 = host.substring(1, host.length - 1)
            return ipv6.isNotEmpty() &&
                ipv6.contains(':') &&
                ipv6.all { it in '0'..'9' || it in 'a'..'f' || it == ':' || it == '.' }
        }

        private fun isValidDomainOrIpv4(host: String): Boolean =
            host.isNotEmpty() &&
                host.split('.').all { label ->
                    label.isNotEmpty() &&
                        !label.startsWith('-') &&
                        !label.endsWith('-') &&
                        label.all { it in '0'..'9' || it in 'a'..'z' || it == '-' || it == '_' }
                }
    }
}
