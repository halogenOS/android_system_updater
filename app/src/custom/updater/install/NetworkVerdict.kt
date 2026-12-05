// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

package custom.updater.install

import android.net.ConnectivityManager
import android.net.Network
import android.net.NetworkCapabilities
import custom.updater.record.MobileDataPolicy
import kotlinx.coroutines.channels.awaitClose
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.callbackFlow
import kotlinx.coroutines.flow.conflate
import kotlinx.coroutines.flow.distinctUntilChanged

enum class NetworkVerdict {
    ALLOWED,
    NEEDS_CONSENT,
    NEEDS_UNMETERED_NETWORK,
}

class MeteredNetworkWatch(private val connectivity: ConnectivityManager) {
    val isMetered: Boolean
        get() {
            val network = connectivity.activeNetwork ?: return false
            val capabilities = connectivity.getNetworkCapabilities(network) ?: return false
            return capabilities.isMetered
        }

    val meteredChanges: Flow<Boolean> = callbackFlow {
        val callback = object : ConnectivityManager.NetworkCallback() {
            override fun onCapabilitiesChanged(network: Network, capabilities: NetworkCapabilities) =
                report(capabilities.isMetered)

            override fun onLost(network: Network) = report(metered = false)

            private fun report(metered: Boolean) {
                val sent = trySend(metered)
                check(sent.isSuccess || sent.isClosed) { "the conflated slot took the network change" }
            }
        }
        connectivity.registerDefaultNetworkCallback(callback)
        awaitClose { connectivity.unregisterNetworkCallback(callback) }
    }.conflate().distinctUntilChanged()
}

private val NetworkCapabilities.isMetered: Boolean
    get() = !hasCapability(NetworkCapabilities.NET_CAPABILITY_NOT_METERED)

fun MobileDataPolicy.judge(metered: Boolean, consentGiven: Boolean): NetworkVerdict = when {
    !metered -> NetworkVerdict.ALLOWED
    this == MobileDataPolicy.ALWAYS -> NetworkVerdict.ALLOWED
    this == MobileDataPolicy.ASK && consentGiven -> NetworkVerdict.ALLOWED
    this == MobileDataPolicy.ASK -> NetworkVerdict.NEEDS_CONSENT
    else -> NetworkVerdict.NEEDS_UNMETERED_NETWORK
}
