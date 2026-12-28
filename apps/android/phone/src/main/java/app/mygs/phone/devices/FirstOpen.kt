package app.mygs.phone.devices

import android.content.Intent
import android.content.SharedPreferences
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.ColorFilter
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.LineBreak
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.repeatOnLifecycle
import app.mygs.core.group.GroupWords
import app.mygs.core.group.Screen
import app.mygs.phone.Answer
import app.mygs.phone.AnswerButton
import app.mygs.phone.EntryFocus
import app.mygs.phone.LocalUpright
import app.mygs.phone.Phone
import app.mygs.phone.PhoneApp
import app.mygs.ui.R
import app.mygs.phone.phoneFocus
import app.mygs.ui.BasicText
import app.mygs.ui.Cue
import app.mygs.ui.MygsColors
import app.mygs.ui.MygsLogo
import app.mygs.ui.Spinner
import app.mygs.ui.group.CircleStyle
import app.mygs.ui.group.NearbyItem
import app.mygs.ui.group.NumberCircle
import app.mygs.ui.group.countdown
import app.mygs.ui.group.nearbyItems
import app.mygs.ui.group.pickLine
import app.mygs.ui.tr
import kotlinx.coroutines.delay

private const val FIRST_OPEN="first_open"
/** Whether the first open still has to be gone through. An app used before this page existed has its [usedKey] already and never sees it. */
internal fun firstOpenWaits(prefs:SharedPreferences,usedKey:String):Boolean {
 if(!prefs.contains(FIRST_OPEN))prefs.edit().putBoolean(FIRST_OPEN,!prefs.contains(usedKey)).apply()
 return prefs.getBoolean(FIRST_OPEN,false)
}
internal fun firstOpenDone(prefs:SharedPreferences)=prefs.edit().putBoolean(FIRST_OPEN,false).apply()

private const val GET="get.mygamestation.app"
/** One search of the network takes two seconds: after this long two of them found nothing. */
private const val NOTHING_MS=5000L

/**
 * What the page shows for the group's [now]. A join request shows as a toast, as over any page. Once in a group the page only waits
 * for the Library to take its place, and keeps what it showed [last].
 */
internal fun firstOpenShows(now:Screen,last:Screen):Screen {
 val page=when(now){is Screen.Approving->now.under;is Screen.Invited->now.under;else->now}
 return if(page is Screen.InGroup)last else page
}

/**
 * The first open: the groups and devices nearby to connect to, then the number to pick there, then the Library. It is Devices' own
 * pairing on a page of its own. Not now, Close and Back leave for the empty Library, and the page does not come back.
 */
@Composable
fun FirstOpenScreen(app:PhoneApp){
 val group=app.group
 val last=remember{arrayOf<Screen>(Screen.Alone())}
 val screen=firstOpenShows(group.screen,last[0]).also{last[0]=it}
 val asking=screen as? Screen.Asking
 val leave={if(group.screen is Screen.Asking)group.cancel();app.firstOpenDone()}
 val hook=remember{{if(group.screen is Screen.Asking)group.cancel() else app.firstOpenDone();true}}
 DisposableEffect(Unit){
  app.nav.devicesBack=hook
  onDispose{if(app.nav.devicesBack===hook)app.nav.devicesBack=null}
 }
 val joined=group.status?.group!=null
 LaunchedEffect(joined){if(joined)app.firstOpenDone()}
 var waited by remember{mutableStateOf(false)}
 val lifecycle=LocalLifecycleOwner.current.lifecycle
 LaunchedEffect(Unit){lifecycle.repeatOnLifecycle(Lifecycle.State.STARTED){while(true){if(group.screen !is Screen.Asking)group.nearby();delay(NOTHING_MS);waited=true}}}
 val alone=screen as? Screen.Alone
 val rows=nearbyItems(alone?.nearby.orEmpty(),member=false)
 val none=waited&&rows.isEmpty()
 val first=remember{FocusRequester()}
 EntryFocus(first,key=asking==null,late=rows.firstOrNull()?.id?:none)
 val upright=LocalUpright.current
 Box(Modifier.fillMaxSize(),Alignment.TopCenter){
  Column(Modifier.widthIn(max=480.dp).fillMaxSize().padding(horizontal=12.dp,vertical=if(upright)24.dp else 12.dp),horizontalAlignment=Alignment.CenterHorizontally){
   Column(Modifier.weight(1f).fillMaxWidth().padding(bottom=12.dp).verticalScroll(rememberScrollState()).padding(top=if(!upright)0.dp else if(asking!=null)160.dp else 64.dp),
    horizontalAlignment=Alignment.CenterHorizontally,verticalArrangement=Arrangement.spacedBy(if(upright)24.dp else 12.dp)){
    if(asking!=null){
     Title(pickLine(asking.digits,asking.to))
     NumberCircle(asking.digits,120.dp,CircleStyle.REQUESTER)
     BasicText(countdown(asking.secondsLeft),style=Phone.Row.copy(color=MygsColors.Muted))
    } else {
     MygsLogo(44.dp)
     Title(if(none)"No device found" else "Connect to your games")
     if(none)GetIt()
     if(rows.isNotEmpty())Column(verticalArrangement=Arrangement.spacedBy(8.dp)){
      rows.forEachIndexed{i,n->key(n.id){NearbyCard(n,if(i==0)Modifier.focusRequester(first) else Modifier,group.sending==n.id){group.ask(n.id)}}}
     }
     Row(verticalAlignment=Alignment.CenterVertically,horizontalArrangement=Arrangement.spacedBy(12.dp)){
      Spinner(16.dp,MygsColors.Muted)
      BasicText("Looking nearby",style=Phone.Row.copy(color=MygsColors.Muted))
     }
    }
   }
   if(asking!=null)PageButton("Cancel",Answer.PLAIN,Modifier.fillMaxWidth().focusRequester(first),Cue.BACK){group.cancel()}
   else if(!none)PageButton("Not now",Answer.PLAIN,Modifier.fillMaxWidth().then(if(rows.isEmpty())Modifier.focusRequester(first) else Modifier),Cue.BACK,leave)
   else {
    val context=LocalContext.current
    val share={context.startActivity(Intent.createChooser(Intent(Intent.ACTION_SEND).setType("text/plain").putExtra(Intent.EXTRA_TEXT,"https://$GET"),null))}
    if(upright)Column(verticalArrangement=Arrangement.spacedBy(12.dp)){
     PageButton("Share the link",Answer.MAIN,Modifier.fillMaxWidth().focusRequester(first),onClick=share)
     PageButton("Not now",Answer.PLAIN,Modifier.fillMaxWidth(),Cue.BACK,leave)
    } else Row(horizontalArrangement=Arrangement.spacedBy(12.dp)){
     PageButton("Not now",Answer.PLAIN,Modifier.weight(1f),Cue.BACK,leave)
     PageButton("Share the link",Answer.MAIN,Modifier.weight(1f).focusRequester(first),onClick=share)
    }
   }
  }
  Box(Modifier.align(Alignment.TopEnd).padding(top=if(upright)12.dp else 4.dp).size(Phone.RowHeight).phoneFocus(leave,cue=Cue.BACK).semantics{contentDescription=tr("Close")},Alignment.Center){
   Image(painterResource(R.drawable.ic_x),null,Modifier.size(20.dp),colorFilter=ColorFilter.tint(MygsColors.Muted))
  }
 }
 // Why an ask was refused; Close hides it until the next refusal.
 var closed by remember(alone?.refused,group.asked){mutableStateOf(false)}
 alone?.refused?.takeIf{!closed}?.let{code->RefusedDialog(group.status?.outgoing.let{o->GroupWords.refusal(code,o?.to,o?.waitSecs)}){closed=true}}
}

@Composable
private fun Title(text:String)=BasicText(text,style=Phone.ItemTitle.copy(fontWeight=FontWeight.Bold,textAlign=TextAlign.Center))

@Composable
private fun PageButton(label:String,answer:Answer,modifier:Modifier,cue:Cue=Cue.CONFIRM,onClick:()->Unit)=AnswerButton(label,answer,modifier.heightIn(min=52.dp),cue,onClick=onClick)

/** Where to get MyGS, when nothing nearby has it. */
@Composable
private fun GetIt()=Column(Modifier.fillMaxWidth().background(MygsColors.Surface,RoundedCornerShape(Phone.CardRadius)).padding(horizontal=16.dp,vertical=20.dp),
 horizontalAlignment=Alignment.CenterHorizontally,verticalArrangement=Arrangement.spacedBy(8.dp)){
 BasicText("First get MyGS on the device your games are on",style=Phone.Row.copy(color=MygsColors.Muted,textAlign=TextAlign.Center,lineBreak=LineBreak.Heading))
 BasicText(GET,style=Phone.ScreenTitle)
}

/** A group or a device nearby, with its one button; the button stays while the device is asked, so a controller keeps its place. */
@Composable
private fun NearbyCard(n:NearbyItem,button:Modifier,asking:Boolean,ask:()->Unit)=Row(Modifier.fillMaxWidth().background(MygsColors.Surface,RoundedCornerShape(Phone.CardRadius)).padding(horizontal=16.dp,vertical=12.dp),
 verticalAlignment=Alignment.CenterVertically,horizontalArrangement=Arrangement.spacedBy(16.dp)){
 Image(painterResource(if(n.title.endsWith(" group"))R.drawable.ic_devices else R.drawable.ic_monitor),null,Modifier.size(24.dp),colorFilter=ColorFilter.tint(MygsColors.Foreground))
 Column(Modifier.weight(1f)){
  BasicText(n.title,style=Phone.Row.copy(fontWeight=FontWeight.SemiBold),maxLines=2,overflow=TextOverflow.Ellipsis)
  BasicText(n.line,style=Phone.Caption,maxLines=1,overflow=TextOverflow.Ellipsis)
 }
 AnswerButton(n.action,if(asking)Answer.PLAIN else Answer.MAIN,button.width(112.dp),asking=asking,onClick=ask)
}
