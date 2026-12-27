package app.mygs.phone

import app.mygs.core.asks.asksFirst
import androidx.core.view.WindowInsetsControllerCompat
import androidx.core.view.WindowInsetsCompat
import androidx.compose.foundation.layout.union
import androidx.compose.foundation.layout.statusBars
import androidx.compose.foundation.layout.navigationBars
import androidx.compose.foundation.layout.asPaddingValues
import android.content.pm.ActivityInfo
import android.os.SystemClock
import androidx.activity.compose.BackHandler
import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.EnterTransition
import androidx.compose.animation.ExitTransition
import androidx.compose.animation.togetherWith
import app.mygs.ui.pageMotion
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.WindowInsetsSides
import androidx.compose.foundation.layout.displayCutout
import androidx.compose.foundation.layout.only
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.unit.LayoutDirection
import app.mygs.ui.rememberArt
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.lazy.grid.LazyGridState
import app.mygs.ui.BasicText
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.input.key.Key
import androidx.compose.ui.input.key.KeyEventType
import androidx.compose.ui.input.key.key
import androidx.compose.ui.input.key.onPreviewKeyEvent
import androidx.compose.ui.input.key.type
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.Dialog
import app.mygs.phone.devices.JoinPick
import app.mygs.phone.devices.JoinPlayer
import app.mygs.phone.devices.JoinScreen
import app.mygs.phone.devices.JoinedScreen
import app.mygs.core.library.Rosters
import app.mygs.ui.onlineHosts
import app.mygs.core.library.LibraryModel
import app.mygs.core.panel.pageFeature
import app.mygs.core.library.Game
import app.mygs.core.library.Title
import app.mygs.phone.controllers.EditorScreen
import app.mygs.phone.controllers.PadTestPage
import app.mygs.phone.devices.DevicesScreen
import app.mygs.phone.devices.FirstOpenScreen
import app.mygs.phone.game.GameScreen
import app.mygs.phone.library.LibraryScreen
import app.mygs.phone.library.LibraryTiles
import app.mygs.phone.questions.QuestionToast
import app.mygs.phone.questions.QuestionWindows
import app.mygs.phone.settings.SettingsScreen
import app.mygs.core.settings.ClientSettings
import app.mygs.phone.play.PhonePlayer
import app.mygs.phone.play.PlayScreen
import app.mygs.core.virtual.VirtualControllers
import app.mygs.ui.MygsColors
import app.mygs.ui.ArtCache
import app.mygs.ui.Cue
import app.mygs.ui.LocalControls
import app.mygs.ui.LocalPadMonitor
import app.mygs.ui.Sounds
import androidx.activity.compose.LocalActivity
import app.mygs.ui.Frost
import app.mygs.ui.LocalFrost
import app.mygs.ui.LocalAskButton
import app.mygs.core.group.GroupController
import app.mygs.core.settings.GameStreamSettings
import app.mygs.core.settings.HostGameValues
import app.mygs.core.asks.AskCenter
import app.mygs.core.asks.HostNotice
import app.mygs.core.asks.HostNotices
import app.mygs.core.asks.NoticeOpens
import app.mygs.core.asks.AskReads
import app.mygs.core.updates.ClientUpdates
import app.mygs.core.updates.updateTitle
import app.mygs.phone.questions.QuestionReads
import app.mygs.phone.downloads.DownloadsScreen
import app.mygs.ui.PageMotion
import app.mygs.ui.PadKeysInDialog

/** Everything the phone's screens use. Created by [PhoneActivity]. */
class PhoneApp(
 val model:LibraryModel,val group:GroupController,val settings:ClientSettings,val virtuals:VirtualControllers,
 val art:ArtCache,val player:PhonePlayer,val sounds:Sounds,
 /** Live input of the phone's own controller under test, fed by [PhoneActivity]. */
 val padMonitor:LocalPadMonitor,
 /** Runs a block on the UI thread (art loads, [rememberArt]). */
 val post:(()->Unit)->Unit,
 val exit:()->Unit,
 /** Starts the stream of [Game] (probe, controller, service): the activity's. */
 private val startPlay:(Title,Game,String?)->Unit={_,_,_->},
 /** The phone as one controller in a host's running game. */
 val joiner:JoinPlayer,
 /** Joins the game running on a host with the picked controller (connection, service): the activity's. */
 private val startJoin:(String,JoinPick)->Unit={_,_->},
 /** Each game's own play overlay values over Settings' defaults: the cache of [hostValues]. */
 val games:GameStreamSettings,
 /** The hosts' copies of each game's own values for this phone. */
 val hostValues:HostGameValues,
 /** The questions that showed by themselves before this start, and where they are kept. */
 seenAsks:List<String> = emptyList(),
 keepAsks:(List<String>)->Unit={},
 /** One line over the app for a moment: what an answer did. */
 private val say:(String)->Unit={},
 val tiles:LibraryTiles=LibraryTiles(model),
 /** Nobody went through the first open yet; [firstOpenOver] is told once when it ends. */
 firstOpen:Boolean=false,
 private val firstOpenOver:()->Unit={},
){
 /** A stream or a joined controller runs: nothing is read or shown meanwhile. */
 val playing get()=player.active||joiner.active
 /** The hosts' open questions and the group's join request. */
 val asks=AskCenter(model::pageFeature,model::onlineHosts,model::submit,post,{playing},seenAsks,keepAsks,{a,d->
  d.message?.let(say)
  val id=a.ask.game
  if(d.play&&id!=null)model.titles.forEach{t->t.copies.firstOrNull{it.hostId==a.hostId&&it.id==id}?.let{startPlay(t,it,null)}}
 },{cue(Cue.ERROR)},{ms,block->android.os.Handler(android.os.Looper.getMainLooper()).postDelayed(block,ms)})
 /** The hosts' other notifications. */
 val notices=HostNotices(model::pageFeature,model::onlineHosts,model::submit,post){asks.refresh(it)}
 val askReads=AskReads(asks,notices){playing}
 /** The family of the controller that sent the last key; null after a key of none. */
 var padFamily by mutableStateOf<String?>(null)
 var updates by mutableStateOf<ClientUpdates?>(null)
 /** The newer version whose toast shows; its card stays in the notifications. */
 var updateToast by mutableStateOf<String?>(null)
 fun tellUpdate(version:String?){
  updateToast=version
  notices.say(version?.let{HostNotice("","MyGS","update:$it",updateTitle(it),"",System.currentTimeMillis(),false,"info",NoticeOpens.UPDATE,job=true)})
 }
 /** A notice's Update: it starts, and Downloads shows how far it is. */
 fun startUpdate(){updates?.row()?.act?.invoke();go(Route.Downloads)}
 /** A Microphone row was switched on: the activity asks for the permission. */
 var askMicrophone:()->Unit={}
 /** The playing game's values ([games]): the stream and the in-game panel read and change these. */
 var playSettings by mutableStateOf(settings)
 val nav=PhoneNav().apply{if(firstOpen)go(Route.FirstOpen)}
 /** The first open ends in the Library, with or without a group. */
 fun firstOpenDone(){if(nav.top==Route.FirstOpen){go(Route.Library);firstOpenOver()}}
 fun go(r:Route)=nav.go(r)
 fun back():Boolean=nav.back()
 var searching by nav::searching
 var query by nav::query
 var filterOpen by nav::filterOpen
 /** The Library's places, kept while a game page is open. */
 val libraryGrid=LazyGridState()
 val libraryRow=LazyListState()
 /** How the Library was last drawn: upright (Grid) or sideways (Shelf); null before it was. */
 var libraryUpright:Boolean?=null
 /** The Downloads page's place. */
 val downloadsList=LazyListState()
 /** The top bar's Filter chip: focus goes back to it when Filter & sort closes, if it opened it ([filterByChip]); else to the cover. */
 val filterChip=FocusRequester()
 var filterByChip=false
 /** The title the Shelf shows, and the Grid last focused or opened, by key; empty is the first tile. */
 var chosen by mutableStateOf("")
 /** The Library's chosen game, set while Library is on top; behind every launcher screen but a game page, which shows its own ([backdropOf]). */
 var backdrop by mutableStateOf<Game?>(null)
 /** The width the Library last drew its covers at: kept for the next start's first page, and the covers ahead are decoded at it. */
 var tilePx by mutableStateOf(0)
 /** The backdrop's last loaded picture, kept here so coming back from a game or the editor does not fade in from plain. */
 var backdropImage by mutableStateOf<androidx.compose.ui.graphics.ImageBitmap?>(null)
 /** Where the words of a game's page upright begin while it is not scrolled, in pixels from the window's top; 0 until it is laid out. */
 var pageWords by androidx.compose.runtime.mutableFloatStateOf(0f)
 /** Whose picture [backdropImage] is, as host/game. */
 var backdropId:String?=null
 /** The game the backdrop shows once its choice has settled; logos measure their halo against its art. */
 var backdropShown by mutableStateOf<Game?>(null)
 /** Play or Resume, from the Library and the game page; [game] is the copy to play. */
 fun play(title:Title,game:Game=title.best(model.playFirst,model::online),launchAction:String?=null){
  // A new start of a game whose extension asks: its host is asked first, and Play goes on whatever comes of it.
  if(asksFirst(game,launchAction)&&!playing&&model.online(game.hostId))asks.beforePlay(game.hostId,game.id){startPlay(title,game,launchAction)}
  else {asks.dropPlay();startPlay(title,game,launchAction)}
 }
 /** What each paired host runs now ([pollRosters]); Devices shows Join on a joinable one. */
 val running=Rosters(model,post)
 val rosters get()=running.all
 /** Asks every online host for its running game, on the model's threads; a host no longer online loses its roster. */
 fun pollRosters(){
  val online=model.onlineHosts().map{it.first}
  running.all=rosters.filterKeys{it in online}
  online.forEach(running::poll)
 }
 init{player.closeOnHost={id,live->running.close(id,live){why->if(why!=null){player.closeFailed(why);cue(Cue.ERROR)}}}}
 /** Join a game running on [hostId] as a controller: the controller pick first. */
 fun join(hostId:String){joiner.message=null;go(Route.Join(hostId))}
 fun joinWith(hostId:String,pick:JoinPick)=startJoin(hostId,pick)
 /** When a direction key last went down (uptime ms): focus that follows it plays a cue. */
 @Volatile var lastMoveAt=0L
 /** A tap and a controller press sound the same. */
 fun cue(c:Cue)=sounds.play(c)
 /** The entry items of the screens and sheets shown now ([EntryFocus]). */
 val entries=mutableListOf<Entry>()
 /** Something in the launcher holds focus; false in touch mode until a controller is used. */
 var focusInside=false
 /** Focuses the open sheet's or the screen's entry item; false when there is none to focus. */
 fun enter():Boolean=entryOf(entries)?.focus?.invoke()==true
}
val LocalPhone=staticCompositionLocalOf<PhoneApp>{error("no phone app")}

/**
 * Whether the app lies sideways however the phone is held: from Play on, through the loading page and the stream, while a join runs ([joined]) and in the layout editor. Everything else turns with the phone, within its rotation lock.
 */
internal fun lies(top:Route,joined:Boolean)=when(top){Route.Playing,is Route.Editor->true;is Route.Join->joined;else->false}

@Composable
fun PhoneRoot(app:PhoneApp){
 val window=LocalActivity.current?.window
 val upright=LocalConfiguration.current.let{it.screenHeightDp>it.screenWidthDp}
 val lies=lies(app.nav.top,app.joiner.active)
 val activity=LocalActivity.current
 LaunchedEffect(lies){activity?.requestedOrientation=if(lies)ActivityInfo.SCREEN_ORIENTATION_SENSOR_LANDSCAPE else ActivityInfo.SCREEN_ORIENTATION_USER}
 // The clock and the battery show upright, as in any app; sideways, and over a game, the app has the whole screen.
 val bars=upright&&app.nav.top !is Route.Playing&&app.nav.top !is Route.Join&&app.nav.top !is Route.Editor
 LaunchedEffect(bars){window?.let{w->WindowInsetsControllerCompat(w,w.decorView).run{WindowInsetsCompat.Type.systemBars().let{if(bars)show(it) else hide(it)}}}}
 CompositionLocalProvider(LocalUpright provides upright,LocalPhone provides app,LocalControls provides phoneControls(app),LocalFrost provides remember(window){window?.let{Frost(it)}},LocalAskButton provides PHONE_ANSWER){
  // Whether anything holds focus, for the root rule ([entersFirst]).
  Box(Modifier.fillMaxSize().onFocusChanged{app.focusInside=it.hasFocus}){Screens(app)}
  QuestionReads(app)
 }
}

@Composable
private fun Screens(app:PhoneApp){
  val nav=app.nav
  fun goBack(){app.cue(Cue.BACK);app.back()}
  BackHandler{goBack()}
  // The stream takes the whole screen, outside the launcher's edges.
  if(nav.top==Route.Playing){PlayScreen(app);return}
  // A join takes the whole screen once it starts; the controller pick sits in the launcher.
  if(nav.top is Route.Join&&app.joiner.active){JoinedScreen(app);return}
  // The editor takes the whole screen too: its layout is placed on the play area.
  (nav.top as? Route.Editor)?.let{EditorScreen(app,it.id);return}
  Box(Modifier.fillMaxSize().background(MygsColors.Background).onPreviewKeyEvent{e->
   val down=e.type==KeyEventType.KeyDown
   when(e.key){
    Key.DirectionUp,Key.DirectionDown,Key.DirectionLeft,Key.DirectionRight->{if(down)app.lastMoveAt=SystemClock.uptimeMillis();false}
    // B is Back; consumed whole so Android does not also send it as the system Back key.
    Key.ButtonB->{if(!down)goBack();true}
    // Once per press: a held shoulder does not run along the tabs.
    Key.ButtonL1,Key.ButtonR1->{if(down&&e.nativeKeyEvent.repeatCount==0&&nav.shift(if(e.key==Key.ButtonR1)1 else -1))app.cue(Cue.PAGE);nav.top in TABS}
    // Select opens the notifications on every screen but a game (docs/design.md section 3).
    Key.ButtonSelect->{if(!down){app.cue(Cue.CONFIRM);app.asks.openList()};true}
    else->false
   }
  }){
   Backdrop(app,nav.top)
   // The cutout's width on both sides, so the bar sits the same whichever way the phone is turned.
   val density=LocalDensity.current
   val cut=WindowInsets.displayCutout
   val side=with(density){maxOf(cut.getLeft(density,LayoutDirection.Ltr),cut.getRight(density,LayoutDirection.Ltr)).toDp()}
   val upright=LocalUpright.current
   val tab=nav.top in TABS
   // Upright the bar floats over a main page, which runs on to the screen's end; the other pages stop at the system's bar.
   val ends=if(!upright)cut.only(WindowInsetsSides.Vertical) else WindowInsets.statusBars.union(cut).only(WindowInsetsSides.Top).let{if(tab)it else it.union(WindowInsets.navigationBars.only(WindowInsetsSides.Bottom))}
   val room=Modifier.fillMaxSize().windowInsetsPadding(ends).padding(horizontal=side+Phone.EdgeX)
   val under=if(upright&&tab)BAR_ROOM+WindowInsets.navigationBars.asPaddingValues().calculateBottomPadding() else 0.dp
   CompositionLocalProvider(LocalBottomRoom provides under){
   Column(room){
    val top=nav.top
    if(top in TABS){if(upright)PageHead(app,top) else TopBar(app,top)}
    Box(Modifier.weight(1f).fillMaxWidth()){
     // Cross-faded through one alpha-multiplying layer per page ([pageMotion]): no offscreen buffer per page.
     AnimatedContent(top,transitionSpec={EnterTransition.None togetherWith ExitTransition.None using null},label="screen"){r->
      Box(Modifier.pageMotion(this,{PAGE_FADE},Motion.Easing)){
      when(r){
       Route.Library->LibraryScreen(app)
       Route.Downloads->DownloadsScreen(app)
       Route.Devices->DevicesScreen(app)
       is Route.PadTest->PadTestPage(app,r)
       Route.Settings->SettingsScreen(app)
       is Route.Game->GameScreen(app,r.key)
       is Route.Editor->{}
       Route.Playing->{}
       is Route.Join->JoinScreen(app,r.hostId)
       Route.FirstOpen->FirstOpenScreen(app)
      }
      }
     }
    }
   }
   }
   // A panel is a page of its own upright: the bar is away under it.
   if(upright&&tab&&nav.sheets==0)BottomBar(app,nav.top)
   Box(room){QuestionToast(app)}
  }
  QuestionWindows(app)
  if(nav.leaving)LeaveDialog(app)
}

/** A page change on the phone: a short cross-fade, no move. */
private val PAGE_FADE=PageMotion(Motion.MICRO,Motion.MICRO)

/** Back on Library: leave MyGS, or stay; focus on Leave, so A leaves and B stays ([Confirm.LEAVE_MYGS]). */
@Composable
private fun LeaveDialog(app:PhoneApp){
 val stay={app.nav.leaving=false}
 Dialog(onDismissRequest=stay){
  PadKeysInDialog()
  val leave=remember{FocusRequester()};val cancel=remember{FocusRequester()}
  DialogFocus(if(Confirm.LEAVE_MYGS.onAction)leave else cancel)
  Column(Modifier.solid(MygsColors.Line).padding(16.dp).dialogKeys(stay),
   verticalArrangement=Arrangement.spacedBy(12.dp)){
   BasicText("Leave MyGS?",style=Phone.ScreenTitle)
   Row(horizontalArrangement=Arrangement.spacedBy(8.dp)){
    DialogButton("Leave",Answer.MAIN,Modifier.focusRequester(leave)){app.exit()}
    DialogButton("Stay",Answer.PLAIN,Modifier.focusRequester(cancel),Cue.BACK){stay()}
   }
  }
 }
}
