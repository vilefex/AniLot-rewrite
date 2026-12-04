package org.aateam.anilot;

import android.content.ActivityNotFoundException;
import android.content.ClipData;
import android.content.ClipboardManager;
import android.content.Context;
import android.content.Intent;
import android.content.pm.PackageManager;
import android.content.pm.ResolveInfo;
import android.graphics.Color;
import android.net.Uri;
import android.os.Build;
import android.os.Bundle;
import android.text.Editable;
import android.text.InputType;
import android.text.TextWatcher;
import android.view.View;
import android.view.ViewGroup;
import android.view.Window;
import android.view.WindowInsets;
import android.view.WindowManager;
import android.view.autofill.AutofillManager;
import androidx.core.content.FileProvider;
import android.widget.EditText;
import android.widget.LinearLayout;
import android.widget.Toast;

import java.util.List;

import dev.gpui.mobile.GpuiInputActivity;

/**
 * Главная Activity AniLot.
 *
 * Наследует GpuiInputActivity из gpui-mobile — именно она создаёт «невидимый» EditText, через который
 * работает экранная клавиатура (без неё в приложении нельзя было ничего ввести), и делает три вещи,
 * которых не умеет чистая NativeActivity:
 *  1. рисует приложение под системными панелями (edge-to-edge) и передаёт в Rust точные отступы:
 *     статус-бар / вырез сверху, кнопки навигации снизу, высоту клавиатуры;
 *  2. открывает ссылки и внешние плееры: mpv-android, VLC, системный (Intent.ACTION_VIEW);
 *  3. копирует текст в буфер обмена;
 *  4. связывает вход с системным менеджером паролей (Android Autofill): поля ввода в интерфейсе
 *     рисует Rust, и система о них ничего не знает, поэтому здесь есть скрытая форма «логин + пароль».
 */
public class MainActivity extends GpuiInputActivity {

    /** Реализована в Rust: platform/mobile/src/lib.rs. Все значения в физических пикселях. */
    private static native void nativeInsets(int top, int bottom, int left, int right, int ime, float density);

    @Override
    protected void onCreate(Bundle state) {
        super.onCreate(state);

        final Window window = getWindow();
        window.addFlags(WindowManager.LayoutParams.FLAG_DRAWS_SYSTEM_BAR_BACKGROUNDS);
        window.setStatusBarColor(Color.TRANSPARENT);
        window.setNavigationBarColor(Color.TRANSPARENT);
        if (Build.VERSION.SDK_INT >= 29) {
            window.setNavigationBarContrastEnforced(false);
            window.setStatusBarContrastEnforced(false);
        }
        if (Build.VERSION.SDK_INT >= 28) {
            WindowManager.LayoutParams lp = window.getAttributes();
            lp.layoutInDisplayCutoutMode = WindowManager.LayoutParams.LAYOUT_IN_DISPLAY_CUTOUT_MODE_SHORT_EDGES;
            window.setAttributes(lp);
        }

        final View decor = window.getDecorView();
        if (Build.VERSION.SDK_INT >= 30) {
            window.setDecorFitsSystemWindows(false);
        } else {
            decor.setSystemUiVisibility(View.SYSTEM_UI_FLAG_LAYOUT_STABLE
                    | View.SYSTEM_UI_FLAG_LAYOUT_FULLSCREEN
                    | View.SYSTEM_UI_FLAG_LAYOUT_HIDE_NAVIGATION);
        }

        decor.setOnApplyWindowInsetsListener((v, insets) -> {
            reportInsets(insets);
            return v.onApplyWindowInsets(insets);
        });
        decor.requestApplyInsets();
    }

    @SuppressWarnings("deprecation")
    private void reportInsets(WindowInsets insets) {
        int top, bottom, left, right, ime;
        if (Build.VERSION.SDK_INT >= 30) {
            android.graphics.Insets bars = insets.getInsets(
                    WindowInsets.Type.systemBars() | WindowInsets.Type.displayCutout());
            android.graphics.Insets keyboard = insets.getInsets(WindowInsets.Type.ime());
            top = bars.top;
            bottom = bars.bottom;
            left = bars.left;
            right = bars.right;
            ime = keyboard.bottom;
        } else {
            top = insets.getStableInsetTop();
            bottom = insets.getStableInsetBottom();
            left = insets.getStableInsetLeft();
            right = insets.getStableInsetRight();
            if (Build.VERSION.SDK_INT >= 28 && insets.getDisplayCutout() != null) {
                top = Math.max(top, insets.getDisplayCutout().getSafeInsetTop());
                left = Math.max(left, insets.getDisplayCutout().getSafeInsetLeft());
                right = Math.max(right, insets.getDisplayCutout().getSafeInsetRight());
            }
            // В «системных» отступах до Android 11 клавиатура уже учтена.
            ime = Math.max(0, insets.getSystemWindowInsetBottom() - insets.getStableInsetBottom());
            if (ime > 0) ime += bottom;
        }
        float density = getResources().getDisplayMetrics().density;
        try {
            nativeInsets(top, bottom, left, right, ime, density);
        } catch (UnsatisfiedLinkError ignored) {
            // Rust-библиотека ещё не загружена — отступы придут при следующем обновлении.
        }
    }

    // ───────────── менеджер паролей (Autofill) ─────────────

    /** Реализована в Rust: platform/mobile/src/lib.rs. Вызывается, когда автозаполнение подставило оба поля. */
    private static native void nativeCredentials(String login, String password);

    private EditText credUser;
    private EditText credPass;
    /** true, пока значения в скрытой форме меняет само приложение (а не автозаполнение). */
    private boolean credOwnEdit;

    private void ensureCredentialViews() {
        if (credUser != null) return;
        credUser = new EditText(this);
        credPass = new EditText(this);
        credUser.setInputType(InputType.TYPE_CLASS_TEXT | InputType.TYPE_TEXT_VARIATION_EMAIL_ADDRESS);
        credPass.setInputType(InputType.TYPE_CLASS_TEXT | InputType.TYPE_TEXT_VARIATION_PASSWORD);
        credUser.setShowSoftInputOnFocus(false);
        credPass.setShowSoftInputOnFocus(false);
        if (Build.VERSION.SDK_INT >= 26) {
            credUser.setAutofillHints(View.AUTOFILL_HINT_USERNAME);
            credPass.setAutofillHints(View.AUTOFILL_HINT_PASSWORD);
            credUser.setImportantForAutofill(View.IMPORTANT_FOR_AUTOFILL_YES);
            credPass.setImportantForAutofill(View.IMPORTANT_FOR_AUTOFILL_YES);
        }
        TextWatcher watcher = new TextWatcher() {
            public void beforeTextChanged(CharSequence s, int start, int count, int after) {}
            public void onTextChanged(CharSequence s, int start, int before, int count) {}
            public void afterTextChanged(Editable e) {
                if (credOwnEdit) return;
                String login = credUser.getText().toString();
                String password = credPass.getText().toString();
                if (login.isEmpty() || password.isEmpty()) return;
                try {
                    nativeCredentials(login, password);
                } catch (UnsatisfiedLinkError ignored) {
                }
                // Пароль не должен «висеть» в скрытом поле.
                credPass.postDelayed(() -> clearCredentialViews(), 1000);
            }
        };
        credUser.addTextChangedListener(watcher);
        credPass.addTextChangedListener(watcher);

        LinearLayout box = new LinearLayout(this);
        box.setOrientation(LinearLayout.VERTICAL);
        // Почти прозрачная (alpha = 0 система считает невидимой и не предлагает автозаполнение).
        box.setAlpha(0.01f);
        box.addView(credUser, new LinearLayout.LayoutParams(2, 2));
        box.addView(credPass, new LinearLayout.LayoutParams(2, 2));
        addContentView(box, new ViewGroup.LayoutParams(ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT));
    }

    private void clearCredentialViews() {
        if (credUser == null) return;
        credOwnEdit = true;
        credUser.setText("");
        credPass.setText("");
        credOwnEdit = false;
    }

    private AutofillManager autofill() {
        if (Build.VERSION.SDK_INT < 26) return null;
        AutofillManager afm = getSystemService(AutofillManager.class);
        return (afm != null && afm.isEnabled()) ? afm : null;
    }

    /** Нажали «Войти»: начинаем сеанс автозаполнения, чтобы после успешного входа система предложила сохранить пароль. */
    public void anilotCredentialsBegin() {
        runOnUiThread(() -> {
            try {
                if (autofill() == null) return;
                ensureCredentialViews();
                clearCredentialViews();
                credUser.requestFocus();
            } catch (Exception ignored) {
            }
        });
    }

    /** Вход удался: передаём логин и пароль системе («Сохранить пароль?»). */
    public void anilotCredentialsSave(final String login, final String password) {
        runOnUiThread(() -> {
            try {
                AutofillManager afm = autofill();
                if (afm == null) return;
                ensureCredentialViews();
                credOwnEdit = true;
                credUser.setText(login);
                credPass.setText(password);
                credOwnEdit = false;
                afm.notifyValueChanged(credUser);
                afm.notifyValueChanged(credPass);
                afm.commit();
                credPass.postDelayed(() -> clearCredentialViews(), 3000);
            } catch (Exception ignored) {
            }
        });
    }

    /** Кнопка «Из менеджера паролей»: показать системный список сохранённых входов. */
    public void anilotCredentialsRequest() {
        runOnUiThread(() -> {
            try {
                AutofillManager afm = autofill();
                if (afm == null) {
                    toast("Включите автозаполнение (менеджер паролей) в настройках Android", true);
                    return;
                }
                ensureCredentialViews();
                clearCredentialViews();
                credUser.requestFocus();
                afm.requestAutofill(credUser);
            } catch (Exception e) {
                toast("Менеджер паролей недоступен: " + e.getMessage(), true);
            }
        });
    }

    private static final String MPV_PACKAGE = "is.xyz.mpv";
    private static final String VLC_PACKAGE = "org.videolan.vlc";

    /**
     * Вызывается из Rust (хук open_url).
     *
     * Ссылки вида {@code anilot-play://<mpv|vlc|system>?u=…&t=…&s=…&sub=…} — запуск внешнего плеера;
     * все остальные открываются как обычные ссылки (браузер, видео-ссылки — через выбор приложения).
     */
    public void anilotOpenUrl(final String url) {
        runOnUiThread(() -> {
            try {
                if (url.startsWith("anilot-play://")) {
                    playExternal(Uri.parse(url));
                } else {
                    openLink(url);
                }
            } catch (Exception e) {
                toast("Не удалось открыть ссылку: " + e.getMessage(), true);
            }
        });
    }

    private void toast(String text, boolean longDuration) {
        Toast.makeText(this, text, longDuration ? Toast.LENGTH_LONG : Toast.LENGTH_SHORT).show();
    }

    private void openLink(String url) {
        Uri uri = Uri.parse(url);
        String lower = url.toLowerCase();
        boolean video = lower.contains(".m3u8") || lower.contains(".mp4") || lower.contains(".webm") || lower.contains(".mkv");
        if (video) {
            openInSystemPlayer(uri, null, 0, null);
            return;
        }
        Intent intent = new Intent(Intent.ACTION_VIEW, uri);
        intent.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK);
        try {
            startActivity(intent);
        } catch (ActivityNotFoundException e) {
            toast("Не нашлось приложения для этой ссылки", true);
        }
    }

    private void playExternal(Uri spec) {
        String target = spec.getHost() == null ? "system" : spec.getHost();
        String link = spec.getQueryParameter("u");
        if (link == null || link.isEmpty()) {
            toast("Нет ссылки на видео", false);
            return;
        }
        String title = spec.getQueryParameter("t");
        int startSec = 0;
        try {
            String s = spec.getQueryParameter("s");
            if (s != null) startSec = Integer.parseInt(s);
        } catch (NumberFormatException ignored) {
        }
        List<String> subs = spec.getQueryParameters("sub");
        Uri media = Uri.parse(link);
        if (media.getScheme() == null || "file".equals(media.getScheme())) {
            // Локальный файл (скачанная серия). Раньше здесь был Uri.fromFile(), а такой адрес с Android 7
            // нельзя передавать другому приложению (FileUriExposedException) — серии не открывались.
            // Отдаём файл через FileProvider (content://) с правом чтения для плеера.
            java.io.File file = new java.io.File("file".equals(media.getScheme()) ? media.getPath() : link);
            if (!file.isFile()) {
                toast("Файл серии не найден", true);
                return;
            }
            try {
                media = FileProvider.getUriForFile(this, getPackageName() + ".fileprovider", file);
            } catch (IllegalArgumentException e) {
                toast("Не удалось открыть файл: " + e.getMessage(), true);
                return;
            }
            // Права для явно названных плееров (для выбора через chooser права выдаёт сам Intent).
            grantUriPermission(MPV_PACKAGE, media, Intent.FLAG_GRANT_READ_URI_PERMISSION);
            grantUriPermission(VLC_PACKAGE, media, Intent.FLAG_GRANT_READ_URI_PERMISSION);
        }

        switch (target) {
            case "mpv":
                launchMpv(media, title, startSec, subs);
                break;
            case "vlc":
                launchVlc(media, title, startSec, subs);
                break;
            default:
                openInSystemPlayer(media, title, startSec, subs);
                break;
        }
    }

    /** mpv-android: https://mpv-android.github.io/mpv-android/intent.html */
    private void launchMpv(Uri media, String title, int startSec, List<String> subs) {
        Intent intent = new Intent(Intent.ACTION_VIEW);
        intent.setDataAndType(media, "video/any");
        intent.setPackage(MPV_PACKAGE);
        intent.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK | Intent.FLAG_GRANT_READ_URI_PERMISSION);
        if (title != null) intent.putExtra("title", title);
        if (startSec > 5) intent.putExtra("position", startSec * 1000); // миллисекунды
        if (subs != null && !subs.isEmpty()) {
            Uri[] uris = new Uri[subs.size()];
            for (int i = 0; i < uris.length; i++) uris[i] = Uri.parse(subs.get(i));
            intent.putExtra("subs", uris);
            intent.putExtra("subs.enable", new Uri[] { uris[0] });
        }
        try {
            startActivity(intent);
        } catch (ActivityNotFoundException e) {
            offerInstall(MPV_PACKAGE, "mpv-android");
        }
    }

    /** VLC для Android: extras title / position (мс) / subtitles_location. */
    private void launchVlc(Uri media, String title, int startSec, List<String> subs) {
        Intent intent = new Intent(Intent.ACTION_VIEW);
        intent.setDataAndType(media, "video/*");
        intent.setPackage(VLC_PACKAGE);
        intent.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK | Intent.FLAG_GRANT_READ_URI_PERMISSION);
        if (title != null) intent.putExtra("title", title);
        if (startSec > 5) intent.putExtra("position", (long) startSec * 1000L);
        if (subs != null && !subs.isEmpty()) intent.putExtra("subtitles_location", subs.get(0));
        try {
            startActivity(intent);
        } catch (ActivityNotFoundException e) {
            offerInstall(VLC_PACKAGE, "VLC");
        }
    }

    /**
     * «Системный» плеер: любое установленное приложение, которое умеет открывать видео по ссылке.
     * Раньше выбор строился только по MIME application/x-mpegURL, которого нет почти ни у кого,
     * поэтому ничего не открывалось. Теперь перебираем несколько типов, и только если подходящего
     * приложения нет — открываем ссылку в браузере (современный Chrome сам играет mp4 и HLS).
     */
    private void openInSystemPlayer(Uri media, String title, int startSec, List<String> subs) {
        String lower = media.toString().toLowerCase();
        String[] types = lower.contains(".m3u8")
                ? new String[] { "video/*", "application/x-mpegURL", "application/vnd.apple.mpegurl", "*/*" }
                : new String[] { "video/*", "*/*" };
        PackageManager pm = getPackageManager();
        for (String type : types) {
            Intent intent = new Intent(Intent.ACTION_VIEW);
            intent.setDataAndType(media, type);
            intent.addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION);
            if ("content".equals(media.getScheme())) {
                // Без ClipData права на content:// не доходят до выбранного в chooser приложения.
                intent.setClipData(ClipData.newRawUri("video", media));
            }
            if (title != null) intent.putExtra("title", title);
            if (startSec > 5) intent.putExtra("position", startSec * 1000);
            List<ResolveInfo> handlers = pm.queryIntentActivities(intent, PackageManager.MATCH_DEFAULT_ONLY);
            boolean usable = false;
            for (ResolveInfo ri : handlers) {
                if (ri.activityInfo != null && !getPackageName().equals(ri.activityInfo.packageName)) {
                    usable = true;
                    break;
                }
            }
            if (!usable) continue;
            Intent chooser = Intent.createChooser(intent, "Открыть в плеере");
            chooser.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK | Intent.FLAG_GRANT_READ_URI_PERMISSION);
            try {
                startActivity(chooser);
                return;
            } catch (ActivityNotFoundException ignored) {
                // пробуем следующий тип
            }
        }
        // Плееров нет — ссылку откроет браузер.
        Intent browser = new Intent(Intent.ACTION_VIEW, media);
        browser.addCategory(Intent.CATEGORY_BROWSABLE);
        browser.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK);
        try {
            startActivity(browser);
            toast("Видеоплеер не найден — открываю в браузере. Лучше установить mpv или VLC.", true);
        } catch (ActivityNotFoundException e) {
            toast("На устройстве нет приложения для воспроизведения видео. Установите mpv или VLC.", true);
        }
    }

    private void offerInstall(String pkg, String name) {
        toast(name + " не установлен — открываю страницу установки", true);
        try {
            Intent market = new Intent(Intent.ACTION_VIEW, Uri.parse("market://details?id=" + pkg));
            market.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK);
            startActivity(market);
        } catch (ActivityNotFoundException e) {
            try {
                Intent web = new Intent(Intent.ACTION_VIEW, Uri.parse("https://play.google.com/store/apps/details?id=" + pkg));
                web.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK);
                startActivity(web);
            } catch (ActivityNotFoundException ignored) {
                toast("Установите " + name + " из магазина приложений", true);
            }
        }
    }

    /** Вызывается из Rust (хук copy_text). */
    public void anilotCopyText(final String text) {
        runOnUiThread(() -> {
            ClipboardManager cm = (ClipboardManager) getSystemService(Context.CLIPBOARD_SERVICE);
            if (cm != null) {
                cm.setPrimaryClip(ClipData.newPlainText("AniLot", text));
                Toast.makeText(this, "Ссылка скопирована", Toast.LENGTH_SHORT).show();
            }
        });
    }
}
