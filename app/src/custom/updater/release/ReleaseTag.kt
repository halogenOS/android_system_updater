// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

package custom.updater.release

class ReleaseTag private constructor(val text: String, val kind: BuildKind) {
    override fun equals(other: Any?): Boolean = other is ReleaseTag && other.text == text

    override fun hashCode(): Int = text.hashCode()

    override fun toString(): String = text

    companion object {
        private const val KIND_SEPARATOR = '-'

        fun parse(text: String): ReleaseTag? {
            val suffix = text.substringAfterLast(KIND_SEPARATOR, missingDelimiterValue = "")
            return BuildKind.entries.firstOrNull { it.tagSuffix == suffix }?.let { ReleaseTag(text, it) }
        }

        private val BuildKind.tagSuffix: String
            get() = when (this) {
                BuildKind.TEST -> "tb"
                BuildKind.RELEASE_CANDIDATE -> "rcb"
                BuildKind.RELEASE -> "rb"
            }
    }
}
