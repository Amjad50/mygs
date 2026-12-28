package app.mygs.receiver.tv

import android.app.Application
import android.graphics.Bitmap
import android.graphics.Canvas
import android.os.Handler
import android.os.Looper
import android.view.KeyEvent
import android.view.PixelCopy
import android.view.View
import android.view.ViewGroup
import android.view.Window
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.compose.ui.semantics.SemanticsNode
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.semantics.getAllSemanticsNodes
import androidx.compose.ui.semantics.getOrNull
import androidx.compose.runtime.MutableState
import androidx.compose.ui.node.RootForTest
import androidx.lifecycle.lifecycleScope
import app.mygs.core.group.GroupController
import app.mygs.core.group.GroupNative
import app.mygs.core.group.Screen
import app.mygs.core.hosts.PairedHost
import app.mygs.core.library.Game
import app.mygs.core.library.HostStatus
import app.mygs.core.library.HostView
import app.mygs.core.library.LibraryModel
import app.mygs.core.library.parseJobs
import app.mygs.core.settings.ClientSettings
import app.mygs.core.settings.GameStreamSettings
import app.mygs.core.settings.HostGameValues
import app.mygs.core.settings.LauncherSettings
import app.mygs.core.updates.ClientUpdates
import app.mygs.receiver.BuildConfig
import app.mygs.receiver.FeatureResponse
import app.mygs.receiver.R
import app.mygs.ui.R as MygsR
import app.mygs.receiver.HapticActuator
import app.mygs.receiver.HapticPattern
import app.mygs.receiver.HapticRouter
import app.mygs.ui.ArtCache
import app.mygs.ui.LanguageRoot
import app.mygs.ui.LocalPadMonitor
import app.mygs.ui.Sounds
import org.json.JSONObject
import kotlinx.coroutines.launch
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Assert.fail
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode
import org.robolectric.annotation.Implementation
import org.robolectric.annotation.Implements
import org.robolectric.shadows.ShadowChoreographer
import java.io.File
import java.time.Duration

/** Test hook, as [JoinPanelShots]: a newer version of the app in the notice, on Downloads and in About, by the app's own screens. */
@RunWith(org.robolectric.RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk=[35],application=Application::class,qualifiers="w960dp-h540dp-xhdpi",shadows=[PageCopy::class])
class UpdateShots {
 private var count=0
 private fun Any.put(name:String,value:Any?){
  @Suppress("UNCHECKED_CAST") (javaClass.getDeclaredField("$name\$delegate").apply{isAccessible=true}.get(this) as MutableState<Any?>).value=value
 }
 private var window:View?=null
 private var screenActivity:ComponentActivity?=null
 private fun roots(v:View?):List<RootForTest> = listOfNotNull(v as? RootForTest)+((v as? ViewGroup)?.let{g->(0 until g.childCount).flatMap{roots(g.getChildAt(it))}}?:emptyList())
 /** Nothing draws this window, so each round lays it out: a list's rows are made only then. */
 private fun settle(){repeat(12){Thread.sleep(40);shadowOf(Looper.getMainLooper()).idleFor(Duration.ofMillis(150));roots(window).forEach{it.measureAndLayoutForTest()}}}

 private fun press(code:Int){for(a in listOf(KeyEvent.ACTION_DOWN,KeyEvent.ACTION_UP))window!!.dispatchKeyEvent(KeyEvent(a,code));settle()}

 private fun shot(name:String,language:String="en",jobs:Boolean=true,version:String?="0.60.0",status:String?=null,working:Boolean=false,percent:Int=0,session:Int?=null,page:()->String?={null},group:GroupNative=PreviewGroup("alone"),act:TvApp.()->Unit){
  val controller=Robolectric.buildActivity(ComponentActivity::class.java)
  controller.get().setTheme(android.R.style.Theme_Material_NoActionBar_Fullscreen)
  val activity=controller.setup().get()
  // A TV has no touch mode: in it Compose leaves clickable items unfocusable.
  activity.window.decorView.requestFocusFromTouch()
  val post:(()->Unit)->Unit={Handler(Looper.getMainLooper()).post(it)}
  val prefs=activity.getSharedPreferences("shot${count++}",0)
  val settings=ClientSettings(prefs,tv=true).apply{changeLanguage(language);changeSounds(false);changeReducedMotion(true)}
  val host=PairedHost("den","Den","192.0.2.1:9",ByteArray(0),quiet=true)
  val games=listOf("Hollow Pines","Castle Quest").mapIndexed{i,n->Game("den","$i".repeat(64),n,n.lowercase(),true,true,false,"local",false)}
  val model=LibraryModel({listOf(host)},{it()},post,call={_,r->reply(JSONObject(r),page())},clientSettings=settings)
  val running=if(!jobs)emptyList() else parseJobs("""{"jobs":[{"id":"j1","kind":"install","category":"downloads","store":"local","title":"Hollow Pines","state":"running","status":"Downloading","fraction":0.6,"done":6000000000,"total":10000000000,"updated":1,"order":1}]}""")
  model.preview(listOf(HostView(host,HostStatus.ONLINE,games,jobs=running,libraryKnown=true)))
  val ui=TvUi(Sounds(activity),settings,post)
  val quiet=object:HapticActuator{override val available=false;override val amplitudeControl=false;override fun play(pattern:HapticPattern){};override fun cancel(){}}
  val app=TvApp(ui,TvNav(),model,{ArtCache(activity,model)},{TvPlayer(HapticRouter(quiet){0L},{JSONObject()},{null})},
   GroupController(group,"","TV","tv",{post{it.run()}}),{_,_,_->},{},{emptyList()},LocalPadMonitor(),
   if(HOME_APP)HomeLists(activity).apply{put("apps",emptyList<HomeApp>());put("inputs",emptyList<HomeInput>())} else null,
   LauncherReveal(cold=false),"apps",FirstOpen(prefs,used=true,home=HOME_APP),{GameStreamSettings(prefs,prefs,tv=true)},{HostGameValues(it,{_,_,_,_->null},{},{60},post)})
  val updates=ClientUpdates(activity,activity.lifecycleScope,model,settings,null,TvNotices::update){false}
  fun part(of:String)=Class.forName("app.mygs.core.updates.$of").declaredConstructors.first{it.parameterCount in 1..3}.apply{isAccessible=true}
  if(version!=null)updates.put("published",part("ClientUpdates\$OnlineOffer").newInstance(part("ReleaseFile").newInstance(version,"","")))
  updates.put(if(version==null)"answer" else "status",status);updates.put("working",working);updates.put("percent",percent);updates.put("sessionId",session)
  app.updates=updates;app.homePresented=true;app.snapshotReady=true
  activity.setContent{LanguageRoot(language){TvRoot(app)}}
  controller.windowFocusChanged(true);window=activity.window.decorView;screenActivity=activity
  settle();app.act();settle()
  val view=activity.window.decorView
  val bitmap=Bitmap.createBitmap(view.width,view.height,Bitmap.Config.ARGB_8888);view.draw(Canvas(bitmap))
  File(System.getProperty("joinShots")?:"build/join-shots").apply{mkdirs()}.resolve("${if(HOME_APP)"launcher" else "tv"}-$name.png").outputStream().use{bitmap.compress(Bitmap.CompressFormat.PNG,100,it)}
  updates.close();TvNotices.items.value=emptyList()
  controller.pause().stop().destroy()
  // The next window opens only while frames run by themselves.
  ShadowChoreographer.setPaused(false);settle()
 }

 /** The start screens: the theme's window picture, Android 12's round mask over the same mark, and the app's own with its light half way. */
 private fun start(){
  val controller=Robolectric.buildActivity(ComponentActivity::class.java);controller.get().setTheme(android.R.style.Theme_Material_NoActionBar_Fullscreen)
  val activity=controller.setup().get();val d=activity.resources.displayMetrics.density
  val w=(960*d).toInt();val h=(540*d).toInt()
  fun save(name:String,draw:(Canvas)->Unit){
   val b=Bitmap.createBitmap(w,h,Bitmap.Config.ARGB_8888);draw(Canvas(b))
   File(System.getProperty("joinShots")?:"build/join-shots","logo").apply{mkdirs()}.resolve("$name.png").outputStream().use{b.compress(Bitmap.CompressFormat.PNG,100,it)}
  }
  val app=if(HOME_APP)"launcher" else "tv"
  save("$app-start"){c->activity.getDrawable(MygsR.drawable.start_window)!!.apply{setBounds(0,0,w,h)}.draw(c)}
  save("$app-start-android12"){c->
   c.drawColor(activity.getColor(MygsR.color.start_ground))
   val side=(144*d).toInt()
   c.clipPath(android.graphics.Path().apply{addCircle(w/2f,h/2f,96*d,android.graphics.Path.Direction.CW)})
   activity.getDrawable(MygsR.drawable.start_mark)!!.apply{setBounds(w/2-side,h/2-side,w/2+side,h/2+side)}.draw(c)
  }
  save("$app-start-light"){c->
   val view=LauncherStartOverlay(activity,true)
   view.measure(View.MeasureSpec.makeMeasureSpec(w,View.MeasureSpec.EXACTLY),View.MeasureSpec.makeMeasureSpec(h,View.MeasureSpec.EXACTLY));view.layout(0,0,w,h);view.draw(c)
   // The animation's own picture moved to its middle, where the overlay puts it.
   val light=activity.getDrawable(R.drawable.launcher_start_light)!!
   val sweep=android.graphics.drawable.VectorDrawable::class.java.getDeclaredMethod("getTargetByName",String::class.java).apply{isAccessible=true}.invoke(light,"sweep")!!
   sweep.javaClass.getMethod("setTranslateX",Float::class.javaPrimitiveType).apply{isAccessible=true}.invoke(sweep,100f)
   val x=(w-104*d)/2;val y=(h-104*d)/2-30*d
   light.setBounds(x.toInt(),y.toInt(),(x+104*d).toInt(),(y+104*d).toInt());light.draw(c)
  }
  controller.pause().stop().destroy()
 }

 /** A host that serves [page] as every game's page and nothing else. */
 private fun reply(request:JSONObject,page:String?)=page?.takeIf{request.getString("path").endsWith("/page")}?.toByteArray()?.let{
  FeatureResponse.decode("""{"request_id":${request.getLong("request_id")},"status":200,"length":${it.size},"content_type":"application/json"}""".toByteArray()+10+it,request.getLong("request_id"))
 }

 /** With no key pressed the selection stays on the page: on what took its item's place, then on the item once it is back. */
 private fun selectionStays(){
  val rows="""{"revision":"1","sections":[{"id":"a","surface":"banner","revision":"1","items":[{"id":"n","kind":"info","label":"Row","text":"Text"}]}]}"""
  var page:String?=null
  fun TvApp.hosts(status:HostStatus=HostStatus.ONLINE,game:(Game)->Game={it}){model.preview(model.views.map{v->v.copy(status=status,games=v.games.map(game))});settle()}
  fun TvApp.at(step:String,item:String?){assertFalse("$step: on the bar",nav.inTabs);assertEquals(step,item,nav.focus["shelf"])}
  fun onGame(name:String,act:TvApp.()->Unit)=shot("selection-$name",jobs=false,page={page}){
   // A playing game's light asks for every frame: without a frame's time between them the test never comes to rest.
   ShadowChoreographer.setPaused(true);ShadowChoreographer.setFrameDelay(Duration.ofMillis(15))
   screenActivity!!.lifecycleScope.launch{watchShelf()};settle();nav.pickGame(model.titles.first().key);settle();settle()
   press(KeyEvent.KEYCODE_DPAD_DOWN);at("opened","main");act()
   hosts{it.copy(running=false)};ShadowChoreographer.setPaused(false)
  }
  onGame("host-away"){
   for(status in listOf(HostStatus.OFFLINE,HostStatus.CHECKING)){hosts(status);at("$status","more");hosts();at("back from $status","main")}
   hosts{it.copy(ready=false)};at("not ready","more");hosts{it.copy(ready=true)};at("ready","main")
   hosts{it.copy(running=true)};at("playing","main");hosts{it.copy(running=false)};at("ended","main")
   // A key of the user's own: what comes back takes nothing.
   hosts(HostStatus.OFFLINE);press(KeyEvent.KEYCODE_DPAD_RIGHT);at("moved","like");hosts();at("back after a move","like")
  }
  onGame("under-notices"){
   nav.noticesOpen=true;settle();hosts(HostStatus.OFFLINE);nav.noticesOpen=false;settle();at("closed","more")
   hosts();at("back","main")
  }
  onGame("no-games"){
   val before=model.views
   model.preview(emptyList());settle();assertFalse("no hosts: on the bar",nav.inTabs)
   model.preview(before);settle();settle();at("back",null);assertEquals("cover",nav.focus["library"])
   press(KeyEvent.KEYCODE_DPAD_DOWN);at("down","main")
  }
  onGame("on-the-bar"){
   repeat(5){if(!nav.inTabs)press(KeyEvent.KEYCODE_DPAD_UP)};assertTrue("the user's own move",nav.inTabs)
   hosts(HostStatus.OFFLINE);assertTrue("taken off the bar",nav.inTabs);hosts();assertTrue("taken off the bar",nav.inTabs)
  }
  page=rows
  onGame("page-row"){
   press(KeyEvent.KEYCODE_DPAD_DOWN);press(KeyEvent.KEYCODE_DPAD_DOWN)
   val button=nav.lastScreenFocused
   page="""{"revision":"2","sections":[]}""";hosts{it.copy(running=true)};settle()
   at("rows gone","main");assertTrue("nothing took the focus",nav.lastScreenFocused!=null&&nav.lastScreenFocused!==button)
  }
  // A button greyed out with its host stays the selected one.
  page="""{"revision":"3","sections":[{"id":"h","surface":"hero","revision":"1","items":[{"id":"edit","kind":"button","label":"Editor","remote":true}]}]}"""
  onGame("greyed"){
   press(KeyEvent.KEYCODE_DPAD_RIGHT);at("editor","hero:edit")
   hosts(HostStatus.OFFLINE);at("greyed","hero:edit");hosts();at("back","hero:edit")
  }
  page=null
  shot("selection-job"){
   val gone=model.views
   nav.home(Tab.DOWNLOADS);settle();press(KeyEvent.KEYCODE_DPAD_DOWN);assertEquals("den:j1",nav.focus["downloads"])
   // Its buttons go with its host: the card has the focus, then the button again.
   for(status in listOf(HostStatus.OFFLINE,HostStatus.ONLINE)){
    model.preview(gone.map{it.copy(status=status)});settle();assertFalse("$status: on the bar",nav.inTabs);assertEquals("$status","den:j1",nav.focus["downloads"])
   }
   model.preview(gone.map{it.copy(jobs=emptyList())});settle();assertFalse("the job left: on the bar",nav.inTabs);assertEquals("update",nav.focus["downloads"])
   model.preview(gone);settle();assertFalse("the job is back: on the bar",nav.inTabs);assertEquals("update",nav.focus["downloads"])
   // Left with RB, the page's item is not lost: the bar's own rules hold.
   press(KeyEvent.KEYCODE_BUTTON_R1);press(KeyEvent.KEYCODE_BUTTON_R1);press(KeyEvent.KEYCODE_BUTTON_L1);assertEquals(Route.Home(Tab.CONTROLLERS),nav.top);assertTrue("the bar follows",nav.lastFocused===nav.tabFocus[Tab.CONTROLLERS])
  }
 }

 /** MyGS Launcher's own screensaver: over the page after its time, then the same selection; its row in Settings, in both languages. */
 private fun ownScreensaver(){
  fun saver(name:String,act:TvApp.()->Unit)=shot("saver-$name"){
   saver.used=true;saver.front=true
   screenActivity!!.lifecycleScope.launch{saver.run({LauncherSettings.saverAfterMs(ui.settings.launcher.saverAfter)}){saverFree(this@shot)}}
   settle();act()
  }
  fun wait(minutes:Long){shadowOf(Looper.getMainLooper()).idleFor(Duration.ofMinutes(minutes));settle()}
  saver("on-downloads"){
   nav.home(Tab.DOWNLOADS);settle();press(KeyEvent.KEYCODE_DPAD_DOWN);val job="den:j1";assertEquals(job,nav.focus["downloads"])
   ui.settings.launcher.changeSaverAfter("2m");settle();wait(3)
   assertTrue("shows",saver.since!=null);assertFalse("the screen is not held",held())
   assertTrue(saver.key(KeyEvent.KEYCODE_DPAD_CENTER,true,0));assertTrue(saver.key(KeyEvent.KEYCODE_DPAD_CENTER,false,0));settle()
   assertTrue("ended",saver.since==null);assertEquals(job,nav.focus["downloads"]);assertFalse(nav.inTabs)
   // The selection is still the live one, not only remembered.
   press(KeyEvent.KEYCODE_DPAD_UP);assertEquals("update",nav.focus["downloads"])
   ui.settings.launcher.changeSaverAfter("off");settle();wait(40);assertTrue("Off",saver.since==null)
  }
  saver("shown"){wait(6);assertTrue(saver.since!=null)}
  // The first open never gets it.
  saver("first-open"){firstOpen.put("step",FirstOpen.Step.SETTINGS);settle();wait(6);assertTrue(saver.since==null);firstOpen.put("step",null)}
  // The first open of a TV without Android's page: no row for the screensaver.
  if(HOME_APP)shot("saver-setup-page"){saver.used=true;firstOpen.put("step",FirstOpen.Step.SETTINGS)}
  if(HOME_APP)for(language in listOf("en","ar"))shot("saver-settings${if(language=="en")"" else "-ar"}",language=language){saver.used=true;nav.home(Tab.SETTINGS);nav.settingsTarget="home" to "home:saver_after"}
 }
 /** The first open, in the order things come: what is there, and that the selection stays where it is when something appears. */
 private fun firstOpen(){
  class Near(var found:Boolean,scene:String="alone",private val made:GroupNative=PreviewGroup(scene)):GroupNative by made{override fun nearby(dir:String)=if(found)made.nearby(dir) else """{"rows":[]}"""}
  fun page(name:String,near:Near,language:String="en",act:TvApp.()->Unit)=shot("first-$name",language=language,group=near){
   // The spinner asks for every frame, as the light in [selectionStays].
   ShadowChoreographer.setPaused(true);ShadowChoreographer.setFrameDelay(Duration.ofMillis(15))
   group.start();group.onForeground();firstOpen.put("step",FirstOpen.Step.CONNECT);act()
  }
  // The page's waits run on the real clock: short of its 5 seconds, or until [text] is there, or gone.
  fun soon(){shadowOf(Looper.getMainLooper()).idleFor(Duration.ofMillis(300));Thread.sleep(200);shadowOf(Looper.getMainLooper()).idleFor(Duration.ofMillis(300));roots(window).forEach{it.measureAndLayoutForTest()}}
  fun until(text:String,there:Boolean=true){repeat(30){if(shows(text)==there)return;settle()};fail("$text: ${if(there)"never came" else "stayed"}")}
  for(l in listOf("en","ar")){
   val end=if(l=="en")"" else "-ar"
   shot("first-welcome$end",language=l){firstOpen.put("step",FirstOpen.Step.WELCOME)}
   page("none$end",Near(false),l){until(if(l=="en")"No device found" else "لم يُعثر على أي جهاز")}
   page("found$end",Near(true,"one"),l){until("Willow");until(if(l=="en")"Skip" else "تخطٍّ")}
  }
  page("steps",Near(false)){
   firstOpen.put("step",FirstOpen.Step.WELCOME);settle();assertEquals("Continue",focused())
   press(KeyEvent.KEYCODE_DPAD_CENTER);assertEquals(FirstOpen.Step.CONNECT,firstOpen.step)
   assertTrue(nav.goBack());settle();assertEquals(FirstOpen.Step.WELCOME,firstOpen.step);assertEquals("Continue",focused())
   assertEquals("MyGS TV may exit, MyGS Launcher stays",HOME_APP,nav.goBack());assertEquals(FirstOpen.Step.WELCOME,firstOpen.step)
  }
  page("start-none",Near(false)){soon();assertEquals(HOME_APP,shows("Skip"));assertTrue(shows("get.mygamestation.app"))}
  // A device that comes while Skip is selected does not take the selection, and can be reached and left.
  val near=Near(false)
  page("found-later",near){
   until("No device found");assertEquals("Skip",focused())
   near.found=true;until("Willow");settle();assertEquals("Skip",focused())
   press(KeyEvent.KEYCODE_DPAD_UP);assertEquals("Willow",focused())
   press(KeyEvent.KEYCODE_DPAD_UP);press(KeyEvent.KEYCODE_DPAD_UP);assertEquals("Cabin group",focused())
   // Gone while selected: Skip has it.
   near.found=false;until("Willow",false);settle();assertEquals("Skip",focused())
   press(KeyEvent.KEYCODE_DPAD_CENTER);assertEquals(if(HOME_APP)FirstOpen.Step.SETTINGS else null,firstOpen.step)
  }
  page("start-found",Near(true)){soon();assertTrue(shows("Willow"));assertEquals(HOME_APP,shows("Skip"))}
  // MyGS TV: the device found first keeps the selection when Skip comes, and the number's page does not take Skip away.
  if(!HOME_APP)page("skip-later",Near(true)){
   soon();settle();assertEquals("Cabin group",focused());until("Skip");settle();assertEquals("Cabin group",focused())
   press(KeyEvent.KEYCODE_DPAD_CENTER);assertTrue(shows("Cancel"));assertTrue(nav.goBack());soon();assertTrue(shows("Skip"))
   assertEquals(FirstOpen.Step.CONNECT,firstOpen.step)
  }
 }
 private fun nodes()=roots(window).flatMap{it.semanticsOwner.getAllSemanticsNodes(mergingEnabled=true)}
 private fun SemanticsNode.words()=config.getOrNull(SemanticsProperties.Text).orEmpty().map{it.text}
 private fun shows(text:String)=nodes().any{text in it.words()}
 /** The first words of the selected item. */
 private fun focused()=nodes().firstOrNull{it.config.getOrNull(SemanticsProperties.Focused)==true}?.words()?.firstOrNull()
 private fun held()=roots(window).any{(it as View).keepScreenOn}

 // One test: Compose's main dispatcher outlives Robolectric's per-test looper, so a later test's effects never run.
 @Test fun shots(){
  val downloads:TvApp.()->Unit={nav.home(Tab.DOWNLOADS)}
  val about:TvApp.()->Unit={nav.home(Tab.SETTINGS);nav.settingsTarget="about" to ""}
  selectionStays()
  firstOpen()
  ownScreensaver()
  start()
  shot("notice"){TvNotices.update("0.60.0")}
  shot("notice-list"){TvNotices.update("0.60.0");nav.noticesOpen=true}
  shot("downloads-ready",act=downloads)
  shot("downloads-loading",status="Downloading 42%",working=true,percent=42,act=downloads)
  shot("downloads-confirm",status="Confirm installation",working=true,session=1,act=downloads)
  shot("downloads-failed",status="Update failed",act=downloads)
  shot("downloads-job-focus"){
   nav.home(Tab.DOWNLOADS);settle()
   assertEquals("Downloads opens on the update","update",nav.focus["downloads"])
   press(KeyEvent.KEYCODE_DPAD_DOWN);assertEquals("den:j1",nav.focus["downloads"])
   press(KeyEvent.KEYCODE_DPAD_UP);assertEquals("Up from the first job","update",nav.focus["downloads"])
   // The button goes as the update runs and comes back as it stops: focus stays with the update.
   for((working,status) in listOf(true to "Downloading 1%",false to "Update failed")){
    updates!!.put("working",working);updates!!.put("status",status);settle()
    press(KeyEvent.KEYCODE_DPAD_DOWN);assertEquals(status,"den:j1",nav.focus["downloads"])
    press(KeyEvent.KEYCODE_DPAD_UP);assertEquals(status,"update",nav.focus["downloads"])
   }
   press(KeyEvent.KEYCODE_DPAD_DOWN)
  }
  // MyGS TV opens on its games. The game just played comes first, and the row shows it whole, not from the one that was first.
  if(!HOME_APP)shot("row-after-game",jobs=false){
   val screen=screenActivity!!
   fun library(first:Int)=model.preview(model.views.map{v->v.copy(games=(0 until 20).map{Game("den","%064d".format(it),"Game $it","game $it",true,true,false,"local",false,lastPlayed=if(it==first)100 else 50L-it)})})
   screen.lifecycleScope.launch{watchShelf()}
   library(0);settle();settle()
   assertEquals("Game 0",libraryShelf!!.tiles.first().title.name)
   // While the game plays Home is gone; it lands on that game.
   screen.setContent{};settle()
   library(7);settle()
   nav.landAfterGame(libraryShelf!!.tiles.first().title.key,libraryShelf!!.tiles.map{it.title.key})
   screen.setContent{LanguageRoot("en"){TvRoot(this)}};settle();settle()
   assertEquals("Game 7",libraryShelf!!.tiles[nav.libraryShelf.firstVisibleItemIndex].title.name)
   assertEquals(0,nav.libraryShelf.firstVisibleItemScrollOffset)
  }
  // The pressed tile goes as its card comes: the card's button has the focus, not the tab bar, and works at once.
  shot("devices-asking"){
   group.start();nav.home(Tab.DEVICES);settle();settle()
   press(KeyEvent.KEYCODE_DPAD_DOWN);assertTrue("on a nearby device: ${nav.focus["devices"]}",nav.focus["devices"]!!.startsWith("n"))
   press(KeyEvent.KEYCODE_DPAD_CENTER);assertTrue("${group.screen}",group.screen is Screen.Asking)
   assertEquals("asking",nav.focus["group"]);assertFalse("the bar has the focus",nav.inTabs)
   press(KeyEvent.KEYCODE_DPAD_CENTER);assertTrue("Cancel: ${group.screen}",group.screen is Screen.Alone)
   assertFalse("back on the page, the bar has the focus",nav.inTabs)
   press(KeyEvent.KEYCODE_DPAD_CENTER);assertTrue("the same device: ${group.screen}",group.screen is Screen.Asking)
   // Moved to the bar by the user, it stays there as the page changes.
   press(KeyEvent.KEYCODE_DPAD_UP);assertTrue(nav.inTabs)
   group.cancel();settle();assertTrue("taken off the bar",nav.inTabs)
  }
  shot("downloads-empty",jobs=false,act=downloads)
  shot("downloads-ar",language="ar",act=downloads)
  shot("about-update",act=about)
  shot("about-current",version=null,status="Up to date",act=about)
 }
}

/** Copies a window as it draws, on the main thread, as the phone's pictures do: Robolectric's own draws it on the thread that asks. */
@Implements(PixelCopy::class)
internal class PageCopy{
 companion object{
  @JvmStatic @Implementation fun request(source:Window,dest:Bitmap,done:PixelCopy.OnPixelCopyFinishedListener,on:Handler){Handler(Looper.getMainLooper()).post{
   val v=source.decorView;val c=Canvas(dest);c.scale(dest.width/v.width.toFloat(),dest.height/v.height.toFloat());v.draw(c)
   on.post{done.onPixelCopyFinished(PixelCopy.SUCCESS)}
  }}
 }
}
