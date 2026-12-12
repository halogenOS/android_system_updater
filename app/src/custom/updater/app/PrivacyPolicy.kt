// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

package custom.updater.app

import android.content.Context
import android.content.res.Resources
import android.util.Log
import custom.updater.R
import custom.updater.ui.components.MarkdownBlock
import custom.updater.ui.components.parseMarkdown
import java.io.IOException
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.withContext

private const val TAG = "PrivacyPolicy"

sealed interface PrivacyPolicyState {
    data object Loading : PrivacyPolicyState

    data object Absent : PrivacyPolicyState

    data class Available(val blocks: List<MarkdownBlock>) : PrivacyPolicyState
}

suspend fun loadPrivacyPolicy(context: Context, io: CoroutineDispatcher): PrivacyPolicyState = withContext(io) {
    val text = try {
        context.resources.openRawResource(R.raw.privacy_policy)
            .bufferedReader(Charsets.UTF_8)
            .use { it.readText() }
    } catch (failure: Resources.NotFoundException) {
        Log.w(TAG, "Privacy policy resource could not be read", failure)
        return@withContext PrivacyPolicyState.Absent
    } catch (failure: IOException) {
        Log.w(TAG, "Privacy policy resource could not be read", failure)
        return@withContext PrivacyPolicyState.Absent
    }
    val blocks = parseMarkdown(text)
    if (blocks.isEmpty()) PrivacyPolicyState.Absent else PrivacyPolicyState.Available(blocks)
}
