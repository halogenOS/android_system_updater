// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

package custom.updater.release

@JvmInline
value class ByteCount(val bytes: Long) : Comparable<ByteCount> {
    init {
        require(bytes >= 0) { "a byte count is never negative: $bytes" }
    }

    override fun compareTo(other: ByteCount): Int = bytes.compareTo(other.bytes)

    operator fun minus(other: ByteCount): ByteCount = ByteCount((bytes - other.bytes).coerceAtLeast(0))
}
