package app.mygs.phone.game

import androidx.compose.ui.layout.positionInRoot
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.graphics.graphicsLayer
import app.mygs.ui.tap
import app.mygs.phone.wholeWindow
import app.mygs.phone.rememberSoft
import app.mygs.phone.drawCover
import app.mygs.phone.BackButton
import app.mygs.phone.LocalUpright
import app.mygs.ui.tr
import androidx.compose.ui.input.key.type
import androidx.compose.ui.input.key.onPreviewKeyEvent
import androidx.compose.ui.input.key.key
import androidx.compose.ui.input.key.KeyEventType
import androidx.compose.ui.input.key.Key
import androidx.compose.ui.focus.focusProperties
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.Image
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.ui.focus.onFocusChanged
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.repeatOnLifecycle
import app.mygs.core.panel.PageTarget
import kotlinx.coroutines.launch
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import app.mygs.ui.BasicText
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.ColorFilter
import androidx.compose.ui.input.InputMode
import androidx.compose.ui.platform.LocalInputModeManager
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import app.mygs.core.library.*
import app.mygs.core.stream.Phase
import app.mygs.core.stream.endedNote
import app.mygs.core.stream.endedTone
import app.mygs.core.virtual.setGameDefault
import app.mygs.phone.Confirm
import app.mygs.phone.Phone
import app.mygs.phone.PhoneApp
import app.mygs.phone.PhoneNav
import app.mygs.phone.library.GameTitle
import app.mygs.phone.EntryFocus
import app.mygs.ui.MygsColors
import app.mygs.ui.ChoiceKind
import app.mygs.ui.Cue
import kotlinx.coroutines.delay
import app.mygs.ui.GamePageSection
import app.mygs.ui.LocalPageAssets
import app.mygs.ui.PageHeroButton
import app.mygs.ui.R
import app.mygs.ui.lockedForPage
import app.mygs.ui.rememberPageAssets
import app.mygs.ui.TellOpened
import app.mygs.phone.rememberPageCover
import app.mygs.ui.Spinner
import app.mygs.phone.questions.GameQuestion

/**
 * The game page on a phone: the game's
 * background art fills the first screen, the logo, a short facts line and the buttons (Play, Resume
 * or Download, Variants, the host's hero button, More, the heart and the default controller) sit
 * at its bottom left. Scrolling down shows About (cover, description, facts), then the page's own
 * sections. More, Variants and the controller list open as right-side sheets; Back and B close a
 * sheet before the page.
 */
@OptIn(ExperimentalLayoutApi::class)
@Composable
fun GameScreen(app:PhoneApp,key:String){
 val model=app.model;val nav=app.nav
 // The ids of the copies this page has shown: it stays with them when the copy in its key leaves.
 val seen=remember(key){HashSet<String>()}
 val title=titleFor(model.titles,key,seen)?:return Gone(app)
 title.copies.mapTo(seen){it.id}
 val game=title.best(model.playFirst,model::online)
 val host=model.host(game.hostId)?.name
 val online=model.online(game.hostId)
 TellOpened(model,key,game,{app.player.active})
 val panel = remember(key) { gamePanelData(app) }
 val target = PageTarget.game(game.hostId, game.id)
 val page = panel.pageFor(target)
 val parts = gamePageParts(page)
 val lock = if (!online) "${host?:"The host"} is offline" else null
 val install=remember(key){InstallTracker()}
 val download=remember(key){DownloadPrompt(install)}
 fun downloadJob(copy:Game)=jobFor(copy,model.jobs(copy.hostId))
 val targets=downloadTargets(null,listOf(game),model::online).targets.filterNot{importLeft(downloadJob(it))}
 val downloadJobs=targets.map(::downloadJob)
 val stopped=downloadJobs.firstOrNull{stoppedWord(it)!=null}
 // A stream of this game that just ended says why, once.
 var note by remember(key){mutableStateOf(app.player.phase.endedNote(key))}
 // A refusal can end the stream before this page ever left (the host answers within a frame): the note follows the phase.
 val ended=app.player.phase.endedNote(key)
 LaunchedEffect(ended){
  if(ended!=null){
   note=ended
   (app.player.phase as? Phase.Ended)?.let{model.refreshHost(it.game.hostId)}
  }
 }
 val here=remember(key){booleanArrayOf(true)}
 DisposableEffect(key){onDispose{here[0]=false;panel.close();app.player.acknowledge()}}
 // Read from the store, not kept: each visit and each choice reads it again, so a deleted or renamed controller does not stay.
 var picked by remember(key){mutableStateOf(0)}
 val controller=remember(key,picked,title.copies){defaultController(app,title,game.source)}
 val sheet=nav.gameSheet
 val jobs = model.jobs(game.hostId)
 LaunchedEffect(target, online, sheet, game.running, jobs.map { it.id to it.state }) { panel.load(target, online) }
 // This game's own values for this phone, read from the copy's host while its page is open.
 LaunchedEffect(title.key, game.hostId, game.id, online) { if (online) app.hostValues.refreshLater(title, game) }
 val selected=download.selected
 val selectedJob=selected?.let(::downloadJob)
 LaunchedEffect(selectedJob?.id,selectedJob?.state){install.job(selectedJob?.state)}
 fun startDownload(copy:Game,launcher:String?=null){
  if(!install.start())return
  model.install(copy,launcher,install::asked){ok->
   note=installNote(ok,model.host(copy.hostId)?.name,code=model.installRefusal)
   // It can come minutes later, after the page: no sound without its line.
   if(!ok){install.failed();if(here[0])app.cue(Cue.ERROR)}
  }
 }
 fun launch(action: String) {
  val copy = model.views.firstOrNull { it.host.id == target.hostId }?.games?.firstOrNull { it.id == target.id }
  if (copy != null && !copy.running && model.online(copy.hostId)) app.play(title, copy, action)
 }

 // Controller focus: the main action on entry (More when nothing can play: a Back button never takes focus), and
 // back on the button that opened a sheet when it closes.
 val main=remember{FocusRequester()}
 val openers=remember{mapOf(PhoneNav.VARIANTS to FocusRequester(),PhoneNav.PANEL to FocusRequester(),PhoneNav.CONTROLLER to FocusRequester())}
 val action=phoneMainAction(game,online,targets)
 LaunchedEffect(action){if(action!=MainAction.INSTALL)download.dismiss()}
 // A running game shows where it plays and who plays it (the host's controller roster).
 // Only while the app is in front: an effect alone goes on in the background.
 val lifecycle=LocalLifecycleOwner.current.lifecycle
 LaunchedEffect(game.hostId,game.isPlaying){if(game.isPlaying)lifecycle.repeatOnLifecycle(Lifecycle.State.STARTED){while(true){app.running.poll(game.hostId);delay(3000)}}}
 val roster=if(game.isPlaying)app.rosters[game.hostId] else null
 // Where it plays: the group's now-playing table, or the roster from a host before it.
 val screenName=game.now?.device?:roster?.screen
 val elsewhere=game.now?.let{!it.yours}?:(screenName!=null&&roster?.screenYours!=true)
 var prompt by remember(target,game.running){mutableStateOf<String?>(null)}
 // An offline host that can be woken shows Wake as the main action.
 val wake=targets.isEmpty()&&model.wakes(game.hostId)
 EntryFocus(if(action==MainAction.BACK&&!wake)openers.getValue(PhoneNav.PANEL) else main,key=key)
 val keyboard=LocalInputModeManager.current.inputMode==InputMode.Keyboard
 val last=remember{arrayOfNulls<String>(1)}
 LaunchedEffect(sheet){val was=last[0];last[0]=sheet;if(was!=null&&sheet==null&&keyboard)runCatching{openers.getValue(was).requestFocus()}}

 // An old refusal goes once the game starts again.
 LaunchedEffect(app.player.phase){val p=app.player.phase;if(p is Phase.Starting||p is Phase.Playing)note=null}
 val sections = parts.about + parts.banners
 val assets = page?.let {
  rememberPageAssets(app.art, game.hostId, it, listOfNotNull(parts.hero?.first) + sections, jobs, app.post)
 }
 val scroll=rememberScrollState()
 val scope=rememberCoroutineScope()
 val upright=LocalUpright.current
 // Upright the page's picture is the cover, and the cover has the game's logo: it is not drawn twice.
 val cover=if(upright)rememberPageCover(app,game) else null
 val soft=if(upright)rememberSoft(cover?.image?:app.backdropImage) else null
 // Y opens More.
 Box(Modifier.fillMaxSize().onPreviewKeyEvent{
  if(it.key!=Key.ButtonY||sheet!=null)false else {if(it.type==KeyEventType.KeyUp){app.cue(Cue.CONFIRM);nav.gameSheet=PhoneNav.PANEL};true}
 }){
  CompositionLocalProvider(LocalPageAssets provides assets) {
  BoxWithConstraints(Modifier.fillMaxSize()){
  val screen=maxHeight
  // Upright the picture fills the page; as the rest comes up, it goes soft behind it.
  if(soft!=null)androidx.compose.foundation.Canvas(Modifier.wholeWindow()){val k=(scroll.value/(size.height*SOFT_BY)).coerceIn(0f,1f);if(k>0f)drawCover(soft,k)}
  val edge=if(upright)4.dp else 12.dp
  Column(Modifier.fillMaxSize().verticalScroll(scroll)){
   // The first screen: the art shows above, the game and its buttons sit low at the left. What does not fit (the seats, a second line of buttons) goes on below it.
   Column(Modifier.fillMaxWidth().heightIn(min=screen).padding(horizontal=edge,vertical=if(upright)8.dp else 20.dp),verticalArrangement=Arrangement.spacedBy(8.dp,Alignment.Bottom)){
    if(cover!=null&&(cover.image!=null||cover.waiting))Spacer(Modifier.height(1.dp).semantics{contentDescription=title.name}.onGloballyPositioned{if(scroll.value==0)app.pageWords=it.positionInRoot().y})
    else GameTitle(app,title,game,Modifier.widthIn(max=if(upright)300.dp else 420.dp).fillMaxWidth().height(if(upright)110.dp else 96.dp),if(upright)Alignment.BottomStart else Alignment.CenterStart)
    if(game.isPlaying)PlayingPill(screenName?.let{"Playing on $it"}?:"Playing")
    Row(Modifier.widthIn(max=640.dp),verticalAlignment=Alignment.CenterVertically){
     (stopped?.let(::stoppedLine)?:titleLine(game,host,online))?.takeIf{!game.isPlaying}?.let{BasicText("$it  ·  ",style=Phone.Caption.copy(color=MygsColors.Warn),maxLines=1)}
     BasicText(listOfNotNull(sourceName(game.source),host,factsLine(game.facts).takeIf{it.isNotEmpty()}).joinToString("  ·  "),style=Phone.Caption,maxLines=if(upright)2 else 1,overflow=TextOverflow.Ellipsis)
    }
    playLine(game)?.let{BasicText(it,style=Phone.Caption,maxLines=1)}
    if(game.facts.reason.isNotEmpty())BasicText(game.facts.reason,style=Phone.Caption.copy(color=MygsColors.Warn),maxLines=2)
    // A failed uninstall or a refused download says why in one plain line; Maintenance keeps Uninstall.
    if(uninstalling(game,jobFor(game,jobs),model.uninstallAsked(game)))Row(verticalAlignment=Alignment.CenterVertically,horizontalArrangement=Arrangement.spacedBy(6.dp)){
     Spinner(12.dp,MygsColors.Muted)
     BasicText("Uninstalling",style=Phone.Caption,maxLines=1)
    }
    jobFailure(jobFor(game,jobs))?.let{BasicText(it,style=Phone.Caption.copy(color=MygsColors.Warn),maxLines=4)}
    note?.let{BasicText(it,style=if(it==app.player.phase.endedNote(key))Phone.Caption.copy(color=MygsColors.forTone(app.player.phase.endedTone(key))) else Phone.Caption,maxLines=2)}
    if(!online)model.wakeStatus[game.hostId]?.let{BasicText(it,style=Phone.Caption,maxLines=2)}
    app.asks.about(game.hostId,game.id)?.let{GameQuestion(app,it)}
    Spacer(Modifier.height(4.dp))
    val m=Modifier.focusRequester(main)
    /** The page's one main button, [wide] as its row upright. */
    @Composable fun Main(wide:Modifier=Modifier){
     val at=m.then(wide)
     if(wake)PageButton("Wake",at,primary=true){model.wakeHost(game.hostId)}
     else when(action){
      MainAction.RESUME->PageButton(if(elsewhere)"Play here" else "Resume",at,primary=true){note=null;app.play(title,game)}
      MainAction.PLAY->PageButton(playWord(game),at,primary=true,busy=app.asks.starting(game.hostId,game.id)){note=null;app.play(title,game)}
      MainAction.INSTALL->if(stopped!=null)PageButton(stoppedWord(stopped)!!,at,primary=true){panel.job(target,"resume",stopped)}
       else PageButton(download.buttonLabel(downloadJobs),at,primary=true,busy=download.buttonStep(downloadJobs)!=null){download.ask(downloadJobs)}
      // Upright, Back is at the page's top.
      MainAction.BACK->if(!upright)PageButton("Back",Modifier.focusProperties{canFocus=false},cue=Cue.BACK){app.back()}
     }
    }
    @Composable fun Closing(){if(canCloseGame(game))PageButton("Close game",Modifier,danger=true){prompt="close"}}
    @Composable fun Hero()=parts.hero?.let{(section,item)->
     key(target,section.id,item.id){PageHeroButton(item.lockedForPage(lock),Modifier){panel.press(target,section.id,item.id,::launch)}}
    }
    @Composable fun Favorite()=Heart(title.favorite){model.mark(title,favorite=!title.favorite){who->note="$who could not save it";app.cue(Cue.ERROR)}}
    // Back up to the buttons from further down shows the whole first screen again.
    val up=Modifier.onFocusChanged{if(it.hasFocus)scope.launch{scroll.animateScrollTo(0)}}
    if(upright)Column(up,verticalArrangement=Arrangement.spacedBy(10.dp)){
     if(canCloseGame(game)||parts.hero!=null)FlowRow(horizontalArrangement=Arrangement.spacedBy(10.dp),verticalArrangement=Arrangement.spacedBy(8.dp)){Closing();Hero()}
     Row(horizontalArrangement=Arrangement.spacedBy(10.dp),verticalAlignment=Alignment.CenterVertically){
      Main(Modifier.weight(1f))
      Favorite()
      RoundMore(Modifier.focusRequester(openers.getValue(PhoneNav.PANEL))){nav.gameSheet=PhoneNav.PANEL}
     }
     // There is more below: a tap brings it, as a swipe does. The arrow is mirrored in Arabic, so it turns the other way.
     val down=if(androidx.compose.ui.platform.LocalLayoutDirection.current==androidx.compose.ui.unit.LayoutDirection.Rtl)-90f else 90f
     Box(Modifier.fillMaxWidth().height(28.dp).focusProperties{canFocus=false}.semantics{contentDescription=tr("About")}.tap(null){scope.launch{scroll.animateScrollTo((scroll.maxValue).coerceAtMost(scroll.viewportSize*2/3))}},Alignment.Center){
      Image(painterResource(R.drawable.ic_chevron_right),null,Modifier.size(18.dp).graphicsLayer{rotationZ=down},colorFilter=ColorFilter.tint(MygsColors.Muted))
     }
    }
    else FlowRow(up,horizontalArrangement=Arrangement.spacedBy(10.dp),verticalArrangement=Arrangement.spacedBy(8.dp),itemVerticalAlignment=Alignment.CenterVertically){
     Main();Closing()
     if(title.copies.size>1)PageButton("Variants",Modifier.focusRequester(openers.getValue(PhoneNav.VARIANTS))){nav.gameSheet=PhoneNav.VARIANTS}
     Hero()
     PageButton("More",Modifier.focusRequester(openers.getValue(PhoneNav.PANEL))){nav.gameSheet=PhoneNav.PANEL}
     Favorite()
     ControllerButton(controller,Modifier.focusRequester(openers.getValue(PhoneNav.CONTROLLER))){nav.gameSheet=PhoneNav.CONTROLLER}
    }
    if(roster!=null&&roster.running){
     Spacer(Modifier.height(4.dp))
     BasicText("Now playing",style=Phone.ScreenTitle)
     PhoneSeats(roster,join={if(roster.joinable&&!roster.joined)app.join(game.hostId)},move={a,b->app.running.swap(game.hostId,a,b){it?.let{why->note=why;app.cue(Cue.ERROR)}}})
    }
   }
   // Scrolling down shows About, then the page's own sections.
   Column(Modifier.fillMaxWidth().padding(start=edge,end=edge,bottom=24.dp),verticalArrangement=Arrangement.spacedBy(10.dp)){
    if(upright){
     if(title.copies.size>1)PageLink(R.drawable.ic_library,"Variants","${title.copies.size} copies",Modifier.focusRequester(openers.getValue(PhoneNav.VARIANTS))){nav.gameSheet=PhoneNav.VARIANTS}
     PageLink(R.drawable.ic_gamepad_2,"Controller",controller.name,Modifier.focusRequester(openers.getValue(PhoneNav.CONTROLLER))){nav.gameSheet=PhoneNav.CONTROLLER}
    }
    About(app,title,game,host.orEmpty())
    if (page != null) sections.forEach { section ->
     key(target, section.id) { GamePageSection(section, page, target, panel, lock, game.running, ::launch) }
    }
   }
  }
 }
  if(upright)BackButton(Modifier.align(Alignment.TopStart).padding(top=4.dp)){app.back()}
  }
  val playing=screenName?:"another device"
  if(prompt=="close")ChoiceSheet(app,game,"Close ${game.name}?","Playing on $playing",listOf(
   SheetChoice("✕","Close game","$playing's stream ends. Unsaved progress may be lost.",ChoiceKind.DANGER){prompt=null;note="Closing ${game.name}";app.running.close(game.hostId){why->note=why?:"${game.name} closed";if(why!=null)app.cue(Cue.ERROR)}},
   SheetChoice("←","Not now","The game keeps running.",ChoiceKind.PLAIN){prompt=null},
  ),safe=!Confirm.CLOSE_GAME.onAction){prompt=null}
  if(action==MainAction.INSTALL&&download.open){
   ChoiceSheet(app,game,downloadQuestion(host),"",listOf(
    SheetChoice("↓","Download","",ChoiceKind.PRIMARY){download.confirm(game,downloadJob(game)){startDownload(it)}},
    SheetChoice("←","Not now","",ChoiceKind.PLAIN,download::dismiss),
   ),dismiss=download::dismiss)
  }
  if(selected!=null)install.launcher?.let{q->LauncherDialog(app,selected,q){answer->
   install.asked(null)
   if(answer!=null)startDownload(selected,answer)
  }}
  // The host's launch question: answering starts the same copy again with the chosen action.
  (app.player.phase as? Phase.Ended)?.takeIf{it.title.key==key}?.let{e->e.question?.let{q->
   val on=model.host(e.game.hostId)?.name
   ChoiceSheet(app,e.game,q.title,q.lines(on?:"The host").joinToString("\n"),
    q.choices(on?:"this host").map{c->SheetChoice(c.mark,c.label,c.detail,ChoiceKind.PRIMARY){app.play(title,e.game,c.id)}}+
     SheetChoice("←","Cancel","",ChoiceKind.PLAIN){app.player.dismissQuestion()},safe=q.opensOnCancel){app.player.dismissQuestion()}
  }}
  when(sheet){
   PhoneNav.VARIANTS->VariantsSheet(app,title,game){model.rememberVariant(title,it);nav.gameSheet=null}
   PhoneNav.PANEL->GamePanelSheet(app, title, game, target, page, panel, ::launch)
   PhoneNav.CONTROLLER->ControllerSheet(app,controller){vc->
    if(setGameDefault(app.virtuals,title,vc.id))picked++ else app.cue(Cue.ERROR)
    nav.gameSheet=null
   }
  }
 }
}

/** How far the page moves, in window heights, until its picture is soft. */
private const val SOFT_BY=0.3f
/** Every copy left the library: one line and the way back. */
@Composable
private fun Gone(app:PhoneApp){
 Column(Modifier.fillMaxSize(),verticalArrangement=Arrangement.Center,horizontalAlignment=Alignment.CenterHorizontally){
  BasicText("This game is no longer on your hosts",style=Phone.ScreenTitle)
  Spacer(Modifier.height(12.dp))
  val library=remember{FocusRequester()}
  EntryFocus(library)
  PageButton("Library",Modifier.focusRequester(library),cue=Cue.BACK){app.back()}
 }
}
