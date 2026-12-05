// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

package custom.updater.install

import android.os.SystemClock
import custom.updater.release.ByteCount
import java.time.Duration

data class DownloadProgress(val downloaded: ByteCount, val total: ByteCount, val remaining: Duration?)

internal class DownloadSpeed {
    private var first: Sample? = null

    fun progressAt(downloaded: ByteCount, total: ByteCount): DownloadProgress {
        val now = Duration.ofMillis(SystemClock.elapsedRealtime())
        val start = first ?: Sample(downloaded, now).also { first = it }
        val elapsed = now - start.at
        val gained = downloaded - start.downloaded
        val remaining = if (elapsed.isZero || gained.bytes == 0L) {
            null
        } else {
            val left = total - downloaded
            Duration.ofMillis((left.bytes.toDouble() * elapsed.toMillis() / gained.bytes).toLong())
        }
        return DownloadProgress(downloaded, total, remaining)
    }

    private data class Sample(val downloaded: ByteCount, val at: Duration)
}
