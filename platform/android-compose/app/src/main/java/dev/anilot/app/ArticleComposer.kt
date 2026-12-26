package dev.anilot.app

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.Send
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.Saver
import androidx.compose.runtime.saveable.listSaver
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.launch

/**
 * Форма комментария к посту — одна на экран и привязана к одной статье (как `ArticleComposer` на desktop).
 * Состояние живёт выше ленивого списка, поэтому черновик не теряется при прокрутке карточки за экран.
 */
class ArticleComposer(private val scope: CoroutineScope, target: Long = 0, draft: String = "", expanded: Boolean = false) {
    /** Статья, к которой относится черновик. */
    var target by mutableStateOf(target)
        private set
    var text by mutableStateOf(draft)
    var open by mutableStateOf(expanded)
        private set
    var sending by mutableStateOf(false)
        private set

    /** Поставить курсор в поле после раскрытия формы (один раз, а не при каждой прокрутке). */
    var wantsFocus = false

    /** Статья, под карточкой которой раскрыта форма (0 — ни под одной). */
    val openId: Long get() = if (open) target else 0

    /** Черновик другой статьи сбрасывается. */
    fun aim(id: Long) {
        if (target != id) {
            target = id
            text = ""
            open = false
        }
    }

    fun toggle(id: Long) {
        aim(id)
        open = !open
        wantsFocus = open
    }

    fun send(onSuccess: () -> Unit, onError: (String?) -> Unit) {
        val id = target
        val message = text.trim()
        if (message.isEmpty() || id <= 0 || sending) return
        sending = true
        scope.launch {
            try {
                Api.addArticleComment(id, message)
                if (target == id) {
                    text = ""
                    open = false
                }
                onSuccess()
            } catch (e: CancellationException) {
                throw e
            } catch (e: Exception) {
                onError(e.message)
            } finally {
                sending = false
            }
        }
    }

    companion object {
        fun saver(scope: CoroutineScope): Saver<ArticleComposer, Any> = listSaver(
            save = { listOf(it.target, it.text, it.open) },
            restore = { ArticleComposer(scope, it[0] as Long, it[1] as String, it[2] as Boolean) },
        )
    }
}

@Composable
fun rememberArticleComposer(): ArticleComposer {
    val scope = rememberCoroutineScope()
    return rememberSaveable(saver = ArticleComposer.saver(scope)) { ArticleComposer(scope) }
}

/** Поле ввода с кнопкой отправки; без входа в аккаунт — приглашение войти. */
@Composable
fun ArticleCommentForm(composer: ArticleComposer, articleId: Long, onSent: () -> Unit, autoFocus: Boolean = true) {
    val ctx = LocalContext.current
    val navigate = LocalNavigate.current
    if (!Auth.authorized) {
        Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
            Text("Войдите в аккаунт, чтобы писать комментарии", Modifier.weight(1f), fontSize = 13.sp, color = pal.muted)
            AniButton("Войти") { navigate("auth") }
        }
        return
    }
    val focus = remember { FocusRequester() }
    val own = composer.target == articleId
    val text = if (own) composer.text else ""
    Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
        OutlinedTextField(
            text,
            {
                composer.aim(articleId)
                composer.text = it
            },
            Modifier.weight(1f).focusRequester(focus),
            maxLines = 5,
            placeholder = { Text("Ваш комментарий") },
            keyboardOptions = KeyboardOptions(capitalization = KeyboardCapitalization.Sentences),
        )
        if (own && composer.sending) {
            IconButton(enabled = false, onClick = {}) { CircularProgressIndicator() }
        } else {
            IconButton(
                enabled = !composer.sending && text.isNotBlank(),
                onClick = {
                    composer.send(
                        onSuccess = {
                            toast(ctx, "Комментарий отправлен")
                            onSent()
                        },
                        onError = { toast(ctx, "Не удалось отправить комментарий: ${it ?: "ошибка"}") },
                    )
                },
            ) { Icon(Icons.AutoMirrored.Filled.Send, contentDescription = "Отправить") }
        }
    }
    if (autoFocus) LaunchedEffect(Unit) {
        if (composer.wantsFocus) {
            composer.wantsFocus = false
            focus.requestFocus()
        }
    }
}

/** Увеличивает счётчик 💬 у загруженной статьи после отправки комментария. */
fun Paged<Article>.countComment(articleId: Long) {
    for (i in items.indices) {
        if (items[i].id == articleId) items[i] = items[i].copy(commentCount = items[i].commentCount + 1)
    }
}
