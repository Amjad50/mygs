package app.mygs.ui

import android.app.Activity
import android.view.MotionEvent
import android.view.SurfaceView
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalWindowInfo
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import app.mygs.core.library.Game
import app.mygs.core.library.Title
import app.mygs.core.settings.ClientSettings
import app.mygs.core.stream.Phase
import app.mygs.core.stream.Quality
import app.mygs.core.stream.StreamPlayer
import app.mygs.core.stream.notice
import app.mygs.receiver.AudioEffects
import app.mygs.receiver.PointerCapture

/** The game being started, asked about or played, with its title; null before and after. */
val Phase.titleAndGame:Pair<Title,Game>? get()=when(this){
 is Phase.Starting->title to game;is Phase.Asking->title to game;is Phase.LauncherNeeded->title to game;is Phase.Playing->title to game;else->null
}

/**
 * What the stream's surface ([view]) asks of the device while it shows. [settings] are the playing values, which the overlay edits,
 * so the refresh match, the audio effects and Frame pacing follow at once. True while an attached mouse is locked to the stream.
 */
@Composable
fun streamSurfaceEffects(player:StreamPlayer,settings:ClientSettings,view:Array<SurfaceView?>,motion:(MotionEvent)->Boolean):Boolean{
 val activity=LocalContext.current as Activity;val facts=player.facts
 // Ask the display for the stream's rate, so 60 fps plays on a 60 Hz cadence.
 LaunchedEffect(facts?.fps,facts?.fpsMillis,settings.matchRefreshMode){
  val fps=facts?.fps?:return@LaunchedEffect
  PlayingDisplayProbe.matchRefresh(activity,view[0]?.holder?.surface,fps,settings,facts?.fpsMillis)
 }
 DisposableEffect(Unit){onDispose{PlayingDisplayProbe.restoreRefresh(activity)}}
 AudioEffects.context=if(settings.systemAudioEffects)activity.applicationContext else null
 VsyncTicks(settings.framePacing!="off")
 // An attached mouse is locked to the stream while it plays; the overlay gets the pointer back.
 val captured=player.phase is Phase.Playing&&!player.menu&&settings.captureMouse
 // Android ends the capture when the window loses focus: it is asked for again when focus returns.
 val focused=LocalWindowInfo.current.isWindowFocused
 LaunchedEffect(captured,focused){if(!captured||focused)view[0]?.let{PointerCapture.set(it,captured,motion)};if(!captured||!focused)player.input.touchpadLifted()}
 return captured
}

/** A chip on the stream while the link is FAIR or POOR; nothing while it is GOOD. */
@Composable
fun ConnectionChip(q:Quality,modifier:Modifier=Modifier,icon:Dp=14.dp,gap:Dp=4.dp,pad:Dp=8.dp){
 val text=q.notice?:return
 val tint=if(q==Quality.POOR)MygsColors.Danger else MygsColors.Warn;val z=LocalControls.current.sizes
 Row(modifier.clip(RoundedCornerShape(z.radius)).background(MygsColors.Scrim.copy(alpha=0.55f)).padding(horizontal=pad,vertical=4.dp),
  verticalAlignment=Alignment.CenterVertically,horizontalArrangement=Arrangement.spacedBy(gap)){
  SettingIcon(R.drawable.ic_wifi_off,icon,tint);CText(text,z.caption.copy(color=tint))
 }
}

/** Over the picture while a live change reattaches the stream. */
@Composable
fun ReconnectingPill(modifier:Modifier){
 val z=LocalControls.current.sizes
 Row(modifier.clip(RoundedCornerShape(z.cardRadius)).background(MygsColors.Scrim.copy(alpha=0.6f)).padding(horizontal=16.dp,vertical=10.dp),
  verticalAlignment=Alignment.CenterVertically,horizontalArrangement=Arrangement.spacedBy(10.dp)){
  Spinner(16.dp);CText("Reconnecting",z.row)
 }
}
