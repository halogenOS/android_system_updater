// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

package custom.updater.record

import android.util.AtomicFile
import android.util.Log
import java.io.IOException
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext

class RecordStore(private val file: AtomicFile, private val io: CoroutineDispatcher) {
    private val writeLock = Mutex()
    private val mutableRecord = MutableStateFlow(readStoredRecord())

    val record: StateFlow<UpdaterRecord> = mutableRecord.asStateFlow()

    suspend fun update(change: (UpdaterRecord) -> UpdaterRecord): UpdaterRecord = writeLock.withLock {
        val next = change(mutableRecord.value)
        if (next != mutableRecord.value) {
            withContext(NonCancellable) {
                if (!withContext(io) { writeRecord(next) }) {
                    Log.e(TAG, "the changed record holds in memory only, until a later write succeeds or the app stops")
                }
                mutableRecord.value = next
            }
        }
        next
    }

    private fun readStoredRecord(): UpdaterRecord {
        if (!file.baseFile.exists()) return UpdaterRecord()
        return try {
            decodeRecord(file.readFully().decodeToString())
        } catch (failure: IOException) {
            Log.e(TAG, "the record cannot be read, the defaults apply", failure)
            UpdaterRecord()
        }
    }

    private fun writeRecord(record: UpdaterRecord): Boolean {
        val stream = try {
            file.startWrite()
        } catch (failure: IOException) {
            Log.e(TAG, "the record file cannot be opened for writing", failure)
            return false
        }
        return try {
            stream.write(encodeRecord(record).encodeToByteArray())
            file.finishWrite(stream)
            true
        } catch (failure: IOException) {
            file.failWrite(stream)
            Log.e(TAG, "the record cannot be written", failure)
            false
        }
    }

    private companion object {
        const val TAG = "RecordStore"
    }
}
