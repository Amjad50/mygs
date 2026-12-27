package app.mygs.phone

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import app.mygs.core.library.libraryFilters

sealed interface Route {
 data object Library:Route
 data class Game(val key:String):Route
 data object Downloads:Route
 data object Devices:Route
 data object Settings:Route
 data class Editor(val id:String):Route
 /** A controller attached to the phone, by input device id, on its live test page. */
 data class PadTest(val deviceId:Int,val name:String):Route
 data object Playing:Route
 /** Devices' Join: pick the controller, then play the game running on [hostId] as that controller. */
 data class Join(val hostId:String):Route
 /** The first open: connect to a group or a device, or not now. */
 data object FirstOpen:Route
}

/** The top bar's tabs, in order; LB and RB move along them. */
val TABS=listOf(Route.Settings,Route.Library,Route.Downloads,Route.Devices)

/** The key focus goes to on entering a library layout: [wanted] while it is still shown, else the first. */
fun focusKey(keys:List<String>,wanted:String):String? = wanted.takeIf{it in keys}?:keys.firstOrNull()

/** The back stack: a tab at the bottom, the screens opened from it above. */
class PhoneNav {
 var stack by mutableStateOf(listOf<Route>(Route.Library));private set
 val top get()=stack.last()
 /** Back on Library: the leave question is open. */
 var leaving by mutableStateOf(false)
 /** The Library's search text and Filter & sort, opened from the top bar; another tab clears them, a game page keeps them. */
 var searching by mutableStateOf(false)
 var query by mutableStateOf("")
 var filterOpen by mutableStateOf(false)
 /** The game page's open sheet: [VARIANTS], [PANEL] or [CONTROLLER]; Back closes it before the page. */
 var gameSheet by mutableStateOf<String?>(null)
 /** The title whose game page opened last: the Grid gives it focus again on return. */
 var lastOpened by mutableStateOf("")
 /** Devices: the member whose sheet is open, by id; Back closes it before the tab. */
 var hostSheet by mutableStateOf<String?>(null)
 /** Devices: Add device, or More (rename, leave), is open, from the top bar; Back closes them through [devicesBack]. */
 var addOpen by mutableStateOf(false)
 var devicesMore by mutableStateOf(false)
 /** Devices: the on-screen controller whose actions sheet is open, by id; Back closes it before the tab. */
 var controllerSheet by mutableStateOf<String?>(null)
 /** Devices: the New controller sheet is open. */
 var newOpen by mutableStateOf(false)
 /** Settings: the open category's id. */
 var settingsCat by mutableStateOf("app")
 /** Settings: a category is open; false is the list of them, on which the tab opens. Another tab brings the list back. */
 var settingsOpen by mutableStateOf(false)
 /** A setting's open list ([app.mygs.ui.SettingMenuHost]) closes with this: true puts focus back on its row. Back closes it first; another screen closes it without focus. */
 var menuClose:((Boolean)->Unit)?=null
 /** Settings, while shown: leaves an open emulator's page and returns true, or false when none is open. */
 var settingsBack:(()->Boolean)?=null
 /** Devices or the first open, while shown: closes an open join dialog or edit and returns true, or false when none is open. */
 var devicesBack:(()->Boolean)?=null
 /** The layout editor, while shown: closes what it has open or asks about unsaved changes and returns true, or false to leave. */
 var editorBack:(()->Boolean)?=null
 /** Right-side sheets open now ([RightSheet]): LB and RB leave the tab alone, and the screen behind does not take focus. */
 var sheets by androidx.compose.runtime.mutableIntStateOf(0)
 /** A top-bar tab holds a controller's focus: a page opened by moving along the tabs leaves it there. */
 var inTabs=false
 /** A tab replaces the stack; any other screen opens above the current one. */
 fun go(r:Route){
  menuClose?.let{menuClose=null;it(false)}
  leaving=false;gameSheet=null;hostSheet=null;controllerSheet=null;newOpen=false;addOpen=false;devicesMore=false
  if(r in TABS&&r!=Route.Settings)settingsOpen=false
  if(r in TABS&&r!=Route.Library){searching=false;query="";filterOpen=false;allDevices()}
  if(r !in TABS)inTabs=false
  if(r is Route.Game)lastOpened=r.key
  stack=if(r in TABS)listOf(r) else stack+r
 }
 /** Ends a device's Browse games: the Library shows every device's again. True when one narrowed it. */
 private fun allDevices():Boolean=libraryFilters.host.isNotEmpty().also{if(it)libraryFilters=libraryFilters.copy(host="")}
 /** False on Library: nothing is left, so the leave question opens. Filter & sort, an open search, then a device's Browse games, close first. */
 fun back():Boolean {
  if(leaving){leaving=false;return true}
  // Cleared before it runs: the list's own unbinding comes a frame later, and the next Back must not land on it.
  menuClose?.let{menuClose=null;it(true);return true}
  if(editorBack?.invoke()==true)return true
  if(devicesBack?.invoke()==true)return true
  if(settingsBack?.invoke()==true)return true
  if(top==Route.Settings&&settingsOpen){settingsOpen=false;return true}
  if(hostSheet!=null){hostSheet=null;return true}
  if(newOpen){newOpen=false;return true}
  if(controllerSheet!=null){controllerSheet=null;return true}
  if(filterOpen){filterOpen=false;return true}
  if(gameSheet!=null){gameSheet=null;return true}
  if(searching&&top==Route.Library){searching=false;query="";return true}
  if(stack.size>1){stack=stack.dropLast(1);return true}
  if(top==Route.Library&&allDevices())return true
  if(top!=Route.Library){stack=listOf(Route.Library);return true}
  leaving=true
  return false
 }
 /** The stream ended: its game page takes the play screen's place; a screen opened above it (the layout editor) stays on top. */
 fun leftPlay(key:String){
  val i=stack.indexOf(Route.Playing)
  // Not on the play screen yet (a start that failed at once): the game page opens above, where its words show.
  if(i<0){if(top!=Route.Game(key))stack=stack+Route.Game(key);return}
  stack=if(stack.getOrNull(i-1)==Route.Game(key))stack.filterIndexed{j,_->j!=i} else stack.toMutableList().also{it[i]=Route.Game(key)}
 }
 /** The join ended: back to where Join was chosen. */
 fun leftJoin(){if(stack.size>1)stack=stack.filter{it !is Route.Join}}
 /** LB (-1) and RB (+1) on a tab; false when not on a tab, at the end, or while a sheet or a list is open. */
 fun shift(d:Int):Boolean {
  if(stack.size>1||sheets>0||menuClose!=null)return false
  val next=TABS.getOrNull(TABS.indexOf(top)+d)?:return false
  go(next);return true
 }
 companion object { const val VARIANTS="variants";const val PANEL="panel";const val CONTROLLER="controller" }
}
