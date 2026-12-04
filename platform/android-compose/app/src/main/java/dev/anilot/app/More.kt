package dev.anilot.app

import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.AccountCircle
import androidx.compose.material.icons.outlined.Download
import androidx.compose.material.icons.outlined.Settings
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp

/** Вкладка «Ещё»: профиль, загрузки и настройки (в нижней панели телефона помещается пять вкладок). */
@Composable
fun MoreScreen(onProfile: () -> Unit, onDownloads: () -> Unit, onSettings: () -> Unit) {
    LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(bottom = 24.dp)) {
        item { Text("Ещё", Modifier.padding(16.dp), style = MaterialTheme.typography.headlineSmall, fontWeight = FontWeight.Bold) }
        item { NavRow(Icons.Outlined.AccountCircle, "Профиль", "Ваш профиль, друзья, списки", onProfile) }
        item {
            NavRow(
                Icons.Outlined.Download, "Загрузки",
                if (DlState.jobs.any { it.active }) "Идёт загрузка…" else "Скачанные серии и очередь", onDownloads,
            )
        }
        item { NavRow(Icons.Outlined.Settings, "Настройки", "Внешний вид, плеер, Shikimori, данные", onSettings) }
    }
}
