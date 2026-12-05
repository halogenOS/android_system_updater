// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

package custom.updater.schedule

import java.time.Duration
import java.time.LocalTime
import java.time.ZonedDateTime

/** A span of local time each night; the product chose the spans below. */
enum class NightSpan(val start: LocalTime, val end: LocalTime) {
    INSTALL(LocalTime.of(1, 0), LocalTime.of(5, 0)),
    RESTART(LocalTime.of(3, 0), LocalTime.of(5, 0));

    fun contains(now: ZonedDateTime): Boolean = !now.toLocalTime().isBefore(start) && now.toLocalTime().isBefore(end)

    fun delayFrom(now: ZonedDateTime): Duration {
        if (contains(now)) return Duration.ZERO
        val today = now.with(start)
        val next = if (today.isAfter(now)) today else today.plusDays(1)
        return Duration.between(now, next)
    }
}
