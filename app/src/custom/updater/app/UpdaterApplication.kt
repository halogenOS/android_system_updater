// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

package custom.updater.app

import android.app.Application
import android.content.Context
import kotlinx.coroutines.MainScope

class UpdaterApplication : Application() {
    val updater: Updater by lazy { Updater(this, MainScope()) }

    override fun onCreate() {
        super.onCreate()
        updater.start()
    }
}

val Context.updater: Updater
    get() = (applicationContext as UpdaterApplication).updater
