// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

package custom.updater.ui.screens

import androidx.compose.runtime.Composable
import androidx.compose.ui.res.stringResource
import custom.updater.R
import custom.updater.ui.components.MarkdownBlock
import custom.updater.ui.components.MarkdownCard
import custom.updater.ui.components.UpdaterDocumentPage

@Composable
fun PrivacyPolicyPage(blocks: List<MarkdownBlock>?, onBack: () -> Unit) {
    UpdaterDocumentPage(
        title = stringResource(R.string.privacy_policy_title),
        backLabel = stringResource(R.string.back),
        onBack = onBack,
    ) {
        if (blocks != null) MarkdownCard(blocks)
    }
}
