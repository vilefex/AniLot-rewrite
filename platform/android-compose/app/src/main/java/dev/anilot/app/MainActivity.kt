package dev.anilot.app

import android.content.Intent
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.consumeWindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.Bookmarks
import androidx.compose.material.icons.outlined.Home
import androidx.compose.material.icons.outlined.MoreHoriz
import androidx.compose.material.icons.outlined.RssFeed
import androidx.compose.material.icons.outlined.Search
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.NavigationBar
import androidx.compose.material3.NavigationBarItem
import androidx.compose.material3.NavigationBarItemDefaults
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.ui.unit.sp
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.navigation.NavType
import androidx.navigation.compose.NavHost
import androidx.navigation.compose.composable
import androidx.navigation.compose.currentBackStackEntryAsState
import androidx.navigation.compose.rememberNavController
import androidx.navigation.navArgument

class MainActivity : ComponentActivity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        Api.init(applicationContext)
        handleLink(intent)
        setContent { App() }
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        handleLink(intent)
    }

    /** Возврат из OAuth Shikimori: `anilot://shikimori?code=…`. */
    private fun handleLink(intent: Intent?) {
        val data = intent?.data ?: return
        if (data.scheme == "anilot" && data.host == "shikimori") DeepLinks.shikiCode = data.toString()
    }
}

private data class NavTab(val route: String, val label: String, val icon: ImageVector)

private val tabs = listOf(
    NavTab("home", "Главная", Icons.Outlined.Home),
    NavTab("feed", "Лента", Icons.Outlined.RssFeed),
    NavTab("search", "Поиск", Icons.Outlined.Search),
    NavTab("bookmarks", "Закладки", Icons.Outlined.Bookmarks),
    // Профиль, загрузки и настройки собраны во вкладке «Ещё» — как на iPhone.
    NavTab("more", "Ещё", Icons.Outlined.MoreHoriz),
)

/** Экраны, открываемые из вкладки «Ещё»: нижняя панель остаётся на месте, подсвечена «Ещё». */
private val moreRoutes = setOf("more", "profile", "downloads", "settings")

@Composable
fun App() {
    LaunchedEffect(Unit) {
        runCatching { Prefs.reload() }
        runCatching { Auth.refresh() }
    }
    AniLotTheme {
        Surface(Modifier.fillMaxSize(), color = MaterialTheme.colorScheme.background) { Root() }
    }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun Root() {
    val nav = rememberNavController()
    val entry by nav.currentBackStackEntryAsState()
    val route = entry?.destination?.route

    fun toTab(r: String) = nav.navigate(r) {
        popUpTo("home") { saveState = true }
        launchSingleTop = true
        restoreState = true
    }
    val openRelease: (Long) -> Unit = { nav.navigate("release/$it") }
    val openProfile: (Long) -> Unit = { nav.navigate("user/$it") }
    val openChannel: (Long) -> Unit = { nav.navigate("channel/$it") }
    val back: () -> Unit = { nav.popBackStack() }

    // Очередь загрузок живёт в Rust-ядре; здесь только опрос её состояния.
    PollDownloads()
    // Ссылка anilot://shikimori?code=… открывает настройки Shikimori, где код обменивается на токен.
    LaunchedEffect(DeepLinks.shikiCode) {
        if (DeepLinks.shikiCode != null) nav.navigate("settings/shikimori") { launchSingleTop = true }
    }

    CompositionLocalProvider(
        LocalOpenProfile provides openProfile,
        LocalOpenChannel provides openChannel,
        LocalNavigate provides { to: String -> nav.navigate(to) },
    ) {
        Scaffold(
            containerColor = MaterialTheme.colorScheme.background,
            bottomBar = {
                if (tabs.any { it.route == route } || route in moreRoutes) {
                    NavigationBar(containerColor = pal.surface) {
                        tabs.forEach { t ->
                            NavigationBarItem(
                                selected = route == t.route || (t.route == "more" && route in moreRoutes),
                                onClick = {
                                    // Повторное нажатие «Ещё» из вложенного экрана возвращает к меню.
                                    if (t.route == "more" && route in moreRoutes && route != "more") {
                                        if (!nav.popBackStack("more", false)) toTab("more")
                                    } else toTab(t.route)
                                },
                                icon = { Icon(t.icon, t.label) },
                                label = { Text(t.label, maxLines = 1, fontSize = 10.sp) },
                                alwaysShowLabel = true,
                                colors = NavigationBarItemDefaults.colors(
                                    selectedIconColor = pal.onAccent,
                                    selectedTextColor = pal.accent,
                                    indicatorColor = pal.accent,
                                    unselectedIconColor = pal.muted,
                                    unselectedTextColor = pal.muted,
                                ),
                            )
                        }
                    }
                }
            },
        ) { pad ->
            NavHost(nav, startDestination = "home", modifier = Modifier.padding(pad).consumeWindowInsets(pad)) {
                composable("home") {
                    HomeScreen(openRelease, { nav.navigate("schedule") }, { nav.navigate("catalog/$it") }, { nav.navigate("auth") })
                }
                composable("feed") { FeedScreen { nav.navigate("article/$it") } }
                composable("search") { SearchScreen(openRelease) }
                composable("bookmarks") { BookmarksScreen(openRelease) { nav.navigate("profile") } }
                composable("more") {
                    MoreScreen({ nav.navigate("profile") }, { nav.navigate("downloads") }, { nav.navigate("settings") })
                }
                composable("downloads") { DownloadsScreen(openRelease, back) }
                composable("profile") {
                    ProfileScreen(null, back, { nav.navigate("settings/account") }, { nav.navigate("friends/$it") }, openRelease)
                }
                composable("settings") { SettingsHub({ nav.navigate(it) }, { nav.navigate("auth") }, back) }
                composable("settings/{page}", listOf(navArgument("page") { type = NavType.StringType })) {
                    SettingsPage(it.arguments?.getString("page").orEmpty(), back) { nav.navigate("auth") }
                }
                composable("comments/{id}", listOf(navArgument("id") { type = NavType.LongType })) {
                    CommentsScreen(it.arguments?.getLong("id") ?: 0L, back)
                }
                composable("voiceovers/{id}", listOf(navArgument("id") { type = NavType.LongType })) {
                    VoiceoversScreen(it.arguments?.getLong("id") ?: 0L, back)
                }
                composable("user-comments/{id}", listOf(navArgument("id") { type = NavType.LongType })) {
                    UserCommentsScreen(it.arguments?.getLong("id") ?: 0L, back)
                }
                composable("collections/{id}", listOf(navArgument("id") { type = NavType.LongType })) {
                    CollectionsScreen(it.arguments?.getLong("id") ?: 0L, back)
                }
                composable("collections-hub") { CollectionsHubScreen(back) }
                composable("collection-editor/{id}", listOf(navArgument("id") { type = NavType.LongType })) {
                    val id = it.arguments?.getLong("id") ?: 0L
                    CollectionEditorScreen(id, back) { saved ->
                        // Новая коллекция сразу открывается вместо редактора; после правки — назад на её страницу.
                        if (id == 0L && saved > 0) nav.navigate("collection/$saved") {
                            popUpTo("collection-editor/{id}") { inclusive = true }
                        } else nav.popBackStack()
                    }
                }
                composable("collection-comments/{id}", listOf(navArgument("id") { type = NavType.LongType })) {
                    CommentsScreen(it.arguments?.getLong("id") ?: 0L, back, collection = true)
                }
                composable("collection/{id}", listOf(navArgument("id") { type = NavType.LongType })) {
                    CollectionScreen(it.arguments?.getLong("id") ?: 0L, back, openRelease)
                }
                composable(
                    "episodes/{id}/{type}",
                    listOf(navArgument("id") { type = NavType.LongType }, navArgument("type") { type = NavType.LongType }),
                ) {
                    EpisodesScreen(it.arguments?.getLong("id") ?: 0L, it.arguments?.getLong("type") ?: 0L, back)
                }
                composable("auth") { LoginScreen(onDone = back) }
                composable("schedule") { ScheduleScreen(back, openRelease) }
                composable("catalog/{kind}", listOf(navArgument("kind") { type = NavType.StringType })) {
                    CatalogScreen(it.arguments?.getString("kind").orEmpty(), back, openRelease)
                }
                composable("release/{id}", listOf(navArgument("id") { type = NavType.LongType })) {
                    ReleaseScreen(it.arguments?.getLong("id") ?: 0L, back, openRelease)
                }
                composable("article/{id}", listOf(navArgument("id") { type = NavType.LongType })) {
                    ArticleScreen(it.arguments?.getLong("id") ?: 0L, back)
                }
                composable("channel/{id}", listOf(navArgument("id") { type = NavType.LongType })) {
                    ChannelScreen(it.arguments?.getLong("id") ?: 0L, back) { aid -> nav.navigate("article/$aid") }
                }
                composable("friends/{id}", listOf(navArgument("id") { type = NavType.LongType })) {
                    FriendsScreen(it.arguments?.getLong("id") ?: 0L, back)
                }
                composable("user/{id}", listOf(navArgument("id") { type = NavType.LongType })) {
                    ProfileScreen(
                        it.arguments?.getLong("id") ?: 0L, back,
                        { nav.navigate("settings/account") }, { fid -> nav.navigate("friends/$fid") }, openRelease,
                    )
                }
            }
        }
    }
}
