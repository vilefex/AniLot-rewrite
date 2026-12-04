package dev.anilot.app

import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.Bookmarks
import androidx.compose.material.icons.outlined.Home
import androidx.compose.material.icons.outlined.Person
import androidx.compose.material.icons.outlined.RssFeed
import androidx.compose.material.icons.outlined.Search
import androidx.compose.material.icons.outlined.Settings
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.NavigationBar
import androidx.compose.material3.NavigationBarItem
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
        setContent { App() }
    }
}

private data class NavTab(val route: String, val label: String, val icon: ImageVector)

private val tabs = listOf(
    NavTab("home", "Главная", Icons.Outlined.Home),
    NavTab("feed", "Лента", Icons.Outlined.RssFeed),
    NavTab("search", "Поиск", Icons.Outlined.Search),
    NavTab("bookmarks", "Закладки", Icons.Outlined.Bookmarks),
    NavTab("profile", "Профиль", Icons.Outlined.Person),
    NavTab("settings", "Ещё", Icons.Outlined.Settings),
)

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

    Scaffold(
        containerColor = MaterialTheme.colorScheme.background,
        bottomBar = {
            if (tabs.any { it.route == route }) {
                NavigationBar {
                    tabs.forEach { t ->
                        NavigationBarItem(
                            selected = route == t.route,
                            onClick = { toTab(t.route) },
                            icon = { Icon(t.icon, t.label) },
                            label = { Text(t.label, maxLines = 1) },
                            alwaysShowLabel = false,
                        )
                    }
                }
            }
        },
    ) { pad ->
        NavHost(nav, startDestination = "home", modifier = Modifier.padding(pad)) {
            composable("home") { HomeScreen(openRelease) { nav.navigate("schedule") } }
            composable("feed") { FeedScreen { nav.navigate("article/$it") } }
            composable("search") { SearchScreen(openRelease) }
            composable("bookmarks") { BookmarksScreen(openRelease) { toTab("profile") } }
            composable("profile") { ProfileScreen(null, null) }
            composable("settings") { SettingsScreen() }
            composable("schedule") { ScheduleScreen({ nav.popBackStack() }, openRelease) }
            composable("release/{id}", listOf(navArgument("id") { type = NavType.LongType })) {
                ReleaseScreen(it.arguments?.getLong("id") ?: 0L, { nav.popBackStack() }, openRelease)
            }
            composable("article/{id}", listOf(navArgument("id") { type = NavType.LongType })) {
                ArticleScreen(it.arguments?.getLong("id") ?: 0L) { nav.popBackStack() }
            }
            composable("user/{id}", listOf(navArgument("id") { type = NavType.LongType })) {
                ProfileScreen(it.arguments?.getLong("id") ?: 0L) { nav.popBackStack() }
            }
        }
    }
}
