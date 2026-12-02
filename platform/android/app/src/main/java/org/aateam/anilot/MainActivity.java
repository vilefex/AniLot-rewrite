package org.aateam.anilot;

import android.content.ClipData;
import android.content.ClipboardManager;
import android.content.Context;
import android.content.Intent;
import android.graphics.Color;
import android.net.Uri;
import android.os.Build;
import android.os.Bundle;
import android.view.View;
import android.view.Window;
import android.view.WindowInsets;
import android.view.WindowManager;
import android.widget.Toast;

import dev.gpui.mobile.GpuiInputActivity;

/**
 * Главная Activity AniLot.
 *
 * Наследует GpuiInputActivity из gpui-mobile — именно она создаёт «невидимый» EditText, через который
 * работает экранная клавиатура (без неё в приложении нельзя было ничего ввести), и делает три вещи,
 * которых не умеет чистая NativeActivity:
 *  1. рисует приложение под системными панелями (edge-to-edge) и передаёт в Rust точные отступы:
 *     статус-бар / вырез сверху, кнопки навигации снизу, высоту клавиатуры;
 *  2. открывает ссылки и внешние плееры (Intent.ACTION_VIEW);
 *  3. копирует текст в буфер обмена.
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

    /** Вызывается из Rust (хук open_url). Видео-ссылки предлагаются во внешние плееры. */
    public void anilotOpenUrl(final String url) {
        runOnUiThread(() -> {
            try {
                Uri uri = Uri.parse(url);
                Intent intent = new Intent(Intent.ACTION_VIEW);
                String lower = url.toLowerCase();
                if (lower.contains(".m3u8")) {
                    intent.setDataAndType(uri, "application/x-mpegURL");
                } else if (lower.contains(".mp4")) {
                    intent.setDataAndType(uri, "video/mp4");
                } else {
                    intent.setData(uri);
                }
                boolean video = intent.getType() != null;
                Intent launch = video ? Intent.createChooser(intent, "Открыть в плеере") : intent;
                launch.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK);
                startActivity(launch);
            } catch (Exception e) {
                Toast.makeText(this, "Не нашлось приложения для этой ссылки", Toast.LENGTH_LONG).show();
            }
        });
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
