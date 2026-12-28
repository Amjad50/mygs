package app.mygs.receiver.tv

import android.content.Intent
import android.content.pm.PackageManager
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.runtime.withFrameNanos
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.repeatOnLifecycle
import app.mygs.core.group.Screen
import app.mygs.core.group.refusalLine
import app.mygs.core.settings.RowGroup
import app.mygs.core.settings.RowSpec
import app.mygs.receiver.R
import app.mygs.ui.R as MygsR
import app.mygs.ui.*
import app.mygs.ui.group.CircleStyle
import app.mygs.ui.group.NearbyItem
import app.mygs.ui.group.NumberCircle
import app.mygs.ui.group.countdown
import app.mygs.ui.group.nearbyItems
import app.mygs.ui.group.pickLine
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.first

// A new install's first open ([FirstOpen]): the welcome, connect, the number, and in MyGS Launcher four of its settings. The pages lie on
// Home's own ground in place of the bar and Home, and use the pairing and the settings the app has anyway.

/** How long the first look around takes: then the page says what it found nothing of, and MyGS TV shows Skip. It goes on looking. */
private const val LOOKED_AFTER_MS=5_000L
private const val LOOK_MS=6_000L
/** The pages' rows and card, and their one button. */
private val PAGE_WIDTH=460.dp
private val PAGE_BUTTON=150.dp
/** The connect page's two cards, side by side. */
private val HALF_WIDTH=400.dp
private val HALF_HEIGHT=220.dp

@Composable
internal fun FirstOpenPages(app:TvApp,step:FirstOpen.Step){
 val group=app.group
 val screen=group.screen
 val join=rememberJoinRequest(group)
 // A refusal shows until it is closed; the next ask has its own.
 var closed by remember(group.asked){mutableStateOf(false)}
 // Kept here: the number's page takes the connect page's place, and Skip must not wait again after it.
 var looked by remember{mutableStateOf(false)}
 LaunchedEffect(step){if(step==FirstOpen.Step.CONNECT){snapshotFlow{app.homePresented}.first{it};delay(LOOKED_AFTER_MS);looked=true}}
 val refused=refusalOf(screen)?.takeUnless{closed}
 BackLayer{
  when{
   join.back()->true
   group.screen is Screen.Approving||group.screen is Screen.Invited->{group.dismiss();true}
   group.screen is Screen.Asking->{group.cancel();true}
   refusalOf(group.screen)!=null&&!closed->{closed=true;true}
   else->app.firstOpen.back()
  }
 }
 val pageShows=screen !is Screen.Asking&&screen !is Screen.Approving&&screen !is Screen.Invited&&refused==null
 // As the bar: hidden while the start picture still shows. Drawn, it counts as Home for what waits for that.
 Box(rememberHomeDrawn(app).fillMaxSize().graphicsLayer{alpha=app.launcherReveal.bar.value}){
  // Pairing takes the place of any page: a request can come, or an ask be answered, on each.
  when{
   screen is Screen.Asking->NumberPage(screen.digits,screen.to,screen.secondsLeft){group.cancel()}
   screen is Screen.Approving||screen is Screen.Invited->Box(Modifier.padding(horizontal=Tv.SafeX,vertical=Tv.SafeY)){JoinRequest(group,join,TAB_START)}
   refused!=null->NoticeCard(refusalLine(refused),"Close",0.dp){closed=true}
   step==FirstOpen.Step.WELCOME->WelcomePage(app.firstOpen.home){app.firstOpen.next()}
   step==FirstOpen.Step.CONNECT->ConnectStep(app,looked)
   else->SettingsStep(app)
  }
  // The keyboard for a group's name fills the screen.
  if(join.typing==null&&!(step==FirstOpen.Step.WELCOME&&pageShows))Box(Modifier.padding(start=Tv.ContentStart,top=30.dp)){MygsLogo(23.dp)}
 }
}

/** What is near, looked for again and again. In a group, it goes on by itself. */
@Composable
private fun ConnectStep(app:TvApp,looked:Boolean){
 val group=app.group
 val screen=group.screen
 val joined=screen is Screen.InGroup
 LaunchedEffect(joined){if(joined)app.firstOpen.next()}
 val lifecycle=LocalLifecycleOwner.current.lifecycle
 LaunchedEffect(Unit){lifecycle.repeatOnLifecycle(Lifecycle.State.STARTED){while(true){group.nearby();delay(LOOK_MS)}}}
 if(!joined)ConnectPage(nearbyItems((screen as? Screen.Alone)?.nearby.orEmpty(),member=false),looked,app.firstOpen.home,{app.firstOpen.next()},group.sending){group.ask(it)}
}

/** One page: its title, with a [logo] over and a [line] under it, over [content], centred on the screen. */
@Composable
private fun FirstPage(title:String,line:String?=null,logo:(@Composable ()->Unit)?=null,content:@Composable ColumnScope.()->Unit){
 Column(Modifier.fillMaxSize(),verticalArrangement=Arrangement.spacedBy(24.dp,Alignment.CenterVertically),horizontalAlignment=Alignment.CenterHorizontally){
  logo?.invoke()
  Column(horizontalAlignment=Alignment.CenterHorizontally,verticalArrangement=Arrangement.spacedBy(8.dp)){
   Txt(title,Tv.PageTitle.copy(textAlign=TextAlign.Center),maxLines=2)
   line?.let{Txt(it,Tv.Row.copy(color=Tv.Muted,textAlign=TextAlign.Center))}
  }
  content()
 }
}

/** The first page, naming the app that opened: MyGS Launcher ([home]) or MyGS TV. */
@Composable
internal fun WelcomePage(home:Boolean,next:()->Unit){
 val button=remember{FocusRequester()}
 WindowFocus(button)
 FirstPage(if(home)"Welcome to My Game Station Launcher" else "Welcome to My Game Station",if(home)"Your apps, inputs and games in one place" else "Play your games on this TV",{MygsLogo(96.dp)}){
  TvButton("Continue",next,Modifier.width(PAGE_BUTTON).focusRequester(button))
 }
}

/**
 * What is near to connect to, beside where to get MyGS. MyGS Launcher ([home]) is of use without a device: Skip is there from
 * the start. MyGS TV shows it once it has [looked], whatever was found, with what is missing without one.
 */
@Composable
internal fun ConnectPage(items:List<NearbyItem>,looked:Boolean,home:Boolean,skip:()->Unit,asking:String?=null,ask:(String)->Unit){
 val first=remember{FocusRequester()};val later=remember{FocusRequester()}
 val ids=items.map{it.id};val skips=home||looked
 // Focus stays where it is, whatever appears. It is set only while nothing has it, or when the focused device is gone.
 val held=remember{arrayOfNulls<String>(1)}
 var turn by remember{mutableIntStateOf(0)}
 LaunchedEffect(ids,skips){if(held[0]!=SKIP&&(held[0]==null||held[0] !in ids))turn++}
 WindowFocus(if(items.isEmpty())later else first,turn)
 fun Modifier.holds(id:String)=onFocusChanged{if(it.isFocused)held[0]=id}
 FirstPage("Connect to your games",if(home)"Recommended. You can add a device later in Devices." else null){
  Row(horizontalArrangement=Arrangement.spacedBy(24.dp)){
   Column(Modifier.size(HALF_WIDTH,HALF_HEIGHT).clip(RoundedCornerShape(Tv.CardRadius)).background(Tv.Surface).padding(horizontal=16.dp)){
    Row(Modifier.padding(top=16.dp,bottom=8.dp),verticalAlignment=Alignment.CenterVertically,horizontalArrangement=Arrangement.spacedBy(12.dp)){
     Spinner(16.dp,Tv.Muted)
     Txt("Looking nearby",Tv.Row.copy(color=Tv.Muted))
    }
    if(items.isNotEmpty())Column(Modifier.fillMaxWidth().weight(1f).verticalScroll(rememberScrollState()).padding(top=4.dp,bottom=16.dp),verticalArrangement=Arrangement.spacedBy(8.dp)){
     // Keyed: a device found or gone above the focused one never leaves focus on another.
     items.forEachIndexed{i,n->key(n.id){DeviceRow(n,n.id==asking,Modifier.holds(n.id).then(if(i==0)Modifier.focusRequester(first) else Modifier)){ask(n.id)}}}
    }
    else if(looked)Box(Modifier.fillMaxWidth().weight(1f).padding(bottom=40.dp),Alignment.Center){Txt("No device found",Tv.ScreenTitle)}
   }
   GetMygsCard()
  }
  // Its place is kept, so nothing moves when it comes.
  Column(Modifier.heightIn(min=if(home)44.dp else 76.dp),verticalArrangement=Arrangement.spacedBy(12.dp),horizontalAlignment=Alignment.CenterHorizontally){
   if(skips){
    if(!home)Txt("There are no games without a device. You can add one later in Devices.",Tv.Row.copy(color=Tv.Muted))
    TvButton("Skip",skip,Modifier.width(PAGE_BUTTON).holds(SKIP).focusRequester(later))
   }
  }
 }
}
private const val SKIP="skip"

/** A group or a device to connect to, with what A does at its end. */
@Composable
private fun DeviceRow(item:NearbyItem,asking:Boolean,modifier:Modifier,onClick:()->Unit)=Row(modifier.fillMaxWidth().height(64.dp)
 .tvFocus(onClick,radius=Tv.ControlRadius,grow=TvControls.rowGrow,kind=FocusLook.ROW)
 .clip(RoundedCornerShape(Tv.ControlRadius)).background(Tv.Raised).padding(horizontal=18.dp),
 verticalAlignment=Alignment.CenterVertically){
 SettingIcon(MygsR.drawable.ic_devices,24.dp,Tv.Foreground)
 Spacer(Modifier.width(14.dp))
 Column(Modifier.weight(1f)){Txt(item.title,Tv.Row.copy(fontWeight=FontWeight.SemiBold));Txt(item.line,Tv.Caption)}
 Spacer(Modifier.width(14.dp))
 if(asking)Asking(Tv.Row.copy(fontWeight=FontWeight.SemiBold)) else Txt(item.action,Tv.Row.copy(fontWeight=FontWeight.SemiBold))
}

/** Where to get MyGS for the device the games are on: the code and the address. */
@Composable
private fun GetMygsCard()=Row(Modifier.size(HALF_WIDTH,HALF_HEIGHT).clip(RoundedCornerShape(Tv.CardRadius)).background(Tv.Surface).padding(horizontal=20.dp),
 verticalAlignment=Alignment.CenterVertically,horizontalArrangement=Arrangement.spacedBy(20.dp)){
 Image(painterResource(R.drawable.qr_get_mygs),null,Modifier.size(150.dp).clip(RoundedCornerShape(Tv.ControlRadius)))
 Column(Modifier.weight(1f),verticalArrangement=Arrangement.spacedBy(8.dp)){
  Txt("Download your version now",Tv.ScreenTitle.copy(lineHeight=22.sp),maxLines=2)
  Txt("Available for PC and phone",Tv.Row.copy(color=Tv.Muted,lineHeight=21.sp),maxLines=2)
  // An address reads left to right in every language.
  LeftToRight{Txt("get.mygamestation.app",Tv.Row.copy(fontWeight=FontWeight.SemiBold))}
 }
}

/** This TV's own ask: the number to pick on [to], the time left, and Cancel. */
@Composable
internal fun NumberPage(digits:Int,to:String,secondsLeft:Int,cancel:()->Unit){
 val button=remember{FocusRequester()}
 WindowFocus(button)
 FirstPage(pickLine(digits,to)){
  NumberCircle(digits,120.dp,CircleStyle.REQUESTER)
  Txt(countdown(secondsLeft),Tv.Row.copy(color=Tv.Muted))
  TvButton("Cancel",cancel,Modifier.width(PAGE_BUTTON).focusRequester(button))
 }
}

/**
 * MyGS Launcher's settings worth a choice on the first day, out of Settings › Home's own [groups] ([homePage]). The two after
 * the screensaver work only with it. Without Android's page for it ([screensaver]) its row would open nothing of use.
 */
internal fun setupRows(groups:List<RowGroup>,screensaver:Boolean):List<RowSpec>{
 val rows=groups.flatMap{it.rows}.associateBy{it.key}
 return listOfNotNull(HOME_ROW,"home:screensaver".takeIf{screensaver},"home:oled_mode","home:turn_off").map(rows::getValue)
}
private const val HOME_ROW="home:default_home"

@Composable
private fun SettingsStep(app:TvApp){
 val activity=LocalContext.current as android.app.Activity
 val ask=rememberStandbyAsk(activity,app.ui.settings.launcher)
 // Android's own screens change two of them: read again when the window has focus.
 val back=app.nav.windowFocus
 val opensMygs=remember(back){isHomeApp(activity)}
 val screensaver=remember{androidPicksScreensaver(activity)}
 SettingMenuHost(Modifier.fillMaxSize()){
  SetupPage(opensMygs,setupRows(homePage(app,activity,emptyMap(),ask),screensaver)){app.firstOpen.next()}
 }
}

@Composable
internal fun SetupPage(opensMygs:Boolean,rows:List<RowSpec>,done:()->Unit){
 val first=remember{FocusRequester()}
 WindowFocus(first)
 FirstPage("Set up this TV"){
  Column(Modifier.width(PAGE_WIDTH),verticalArrangement=Arrangement.spacedBy(8.dp)){
   rows.forEach{row->when(row){
    is RowSpec.Link->if(row.key==HOME_ROW)LinkRow("Home button opens MyGS",if(opensMygs)"On" else "Choose",Modifier.focusRequester(first),{SetupIcon(MygsR.drawable.ic_tv)},onClick=row.open)
     else LinkRow(row.info.title,row.value,leading={SetupIcon(MygsR.drawable.ic_timer)},onClick=row.open)
    is RowSpec.Toggle->SettingRow(row.info.title,onClick={row.change(!row.value)},leading={SetupIcon(MygsR.drawable.ic_clock)}){SwitchKnob(row.value)}
    is RowSpec.Pick<*>->OffRow(row)
    else->{}
   }}
  }
  TvButton("Done",done,Modifier.width(PAGE_BUTTON))
 }
}
/** A opens the list of times. */
@Composable
private fun <T> OffRow(off:RowSpec.Pick<T>){
 val c=choiceState(off.choices,off.value,off.change)
 LinkRow("Turn the TV off after",off.choices[c.index].label,c.modifier,{SetupIcon(MygsR.drawable.ic_power)},onClick=c.open)
}
@Composable
private fun SetupIcon(res:Int)=SettingIcon(res,20.dp,Tv.Foreground)

/** Whether the Home button opens this app. */
private fun isHomeApp(context:android.content.Context)=runCatching{
 context.packageManager.resolveActivity(Intent(Intent.ACTION_MAIN).addCategory(Intent.CATEGORY_HOME),PackageManager.MATCH_DEFAULT_ONLY)?.activityInfo?.packageName==context.packageName
}.getOrDefault(false)
