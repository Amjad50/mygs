package app.mygs.receiver.tv

import android.content.Context
import android.content.Intent
import android.os.SystemClock
import android.provider.Settings
import android.view.KeyEvent
import android.view.MotionEvent
import androidx.activity.compose.BackHandler
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalView
import androidx.core.view.WindowInsetsCompat
import androidx.core.view.WindowInsetsControllerCompat
import app.mygs.core.settings.LauncherSettings
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.collectLatest
import kotlinx.coroutines.flow.first
import java.io.File
import kotlin.math.abs

/** Android has a page to choose the screensaver. Google TV has none, so there MyGS Launcher starts its own ([OwnScreensaver]). */
internal fun androidPicksScreensaver(context:Context)=context.packageManager.resolveActivity(Intent(Settings.ACTION_DREAM_SETTINGS),0)!=null

/**
 * MyGS Launcher's screensaver where Android offers no choice of one: [DreamScreen] over the launcher's page after a time
 * without input. The press that ends it does nothing else: it is swallowed until it is let go. Main thread only.
 */
internal class OwnScreensaver(private val now:()->Long=SystemClock::uptimeMillis){
 /** This TV needs it. */
 var used by mutableStateOf(false)
 /** The launcher's window is on screen and has the focus: no app, Android screen or window of its own lies over the page. */
 var front by mutableStateOf(false)
 /** When it started; null while it does not show. */
 var since by mutableStateOf<Long?>(null);private set
 /** Test hook: its times pass this many times faster. */
 var speed=1L
 private var input=now()
 private var woken=-JOIN_MS
 /** The keys of the press that ended it, until each is let go. */
 private val keys=androidx.compose.runtime.mutableStateSetOf<Int>()
 /** Back ended it and is still down. From Android 16 its release reaches the page as the system's own back, before the key. */
 val backHeld get()=KeyEvent.KEYCODE_BACK in keys
 private var touch=false
 /** Each controller's stick, hat and trigger values as its last input left them. */
 private val axes=HashMap<Int,FloatArray>()
 /** The controllers whose stick or trigger ended it, until it is back. */
 private val moved=HashSet<Int>()

 /** Shows it whenever [after] ms (0 is never) pass without input while [free]. */
 suspend fun run(after:()->Long,free:()->Boolean)=snapshotFlow{if(used&&front&&free())after() else 0L}.collectLatest{ms->
  end()
  if(ms<=0L)return@collectLatest
  input=now()
  while(true){
   while(true){val left=input+ms/speed-now();if(left<=0)break;delay(left)}
   since=now()
   snapshotFlow{since}.first{it==null}
  }
 }
 fun end(){since=null}
 /** Ends it for an input that comes no other way (the Home button); false when it did not show. */
 fun wake():Boolean{input=now();if(since==null)return false;woken=input;end();return true}
 /** The press goes on: one button can arrive as a key and as an axis. */
 private fun waking()=now()-woken<JOIN_MS
 /** The launcher lost its window: the releases go elsewhere. */
 fun lost(){keys.clear();moved.clear();touch=false;woken=-JOIN_MS}

 /** True swallows the key. */
 fun key(code:Int,down:Boolean,repeat:Int):Boolean{
  if(!down){input=now();return keys.remove(code)||since!=null}
  if(wake()||repeat==0&&waking()){keys+=code;return true}
  if(repeat>0)return code in keys
  // Pressed anew: its release never came.
  keys-=code
  return false
 }
 /** A controller's axes ([AXES]). True swallows the event. */
 fun axes(device:Int,values:FloatArray):Boolean{
  val last=axes.getOrPut(device){FloatArray(values.size)}
  // A stick at rest trembles: only a real move is input.
  val far=values.indices.any{abs(values[it]-last[it])>AXIS_MOVE}
  if(device in moved){
   if(far&&now()-woken<STUCK_MS)return true
   moved-=device
   if(!far)return true
  }
  if(!far)return since!=null
  if(wake()||waking()||keys.isNotEmpty()){moved+=device;return true}
  values.copyInto(last)
  return false
 }
 /** True swallows the touch. */
 fun touch(action:Int):Boolean{
  if(wake()||action==MotionEvent.ACTION_DOWN&&waking())touch=action!=MotionEvent.ACTION_UP&&action!=MotionEvent.ACTION_CANCEL
  else if(!touch)return false
  else if(action==MotionEvent.ACTION_UP||action==MotionEvent.ACTION_CANCEL)touch=false
  return true
 }
 companion object{
  const val JOIN_MS=300L
  /** Longer than this away from its rest, a stick is taken as resting there. */
  const val STUCK_MS=3000L
  const val AXIS_MOVE=0.2f
  val AXES=intArrayOf(MotionEvent.AXIS_X,MotionEvent.AXIS_Y,MotionEvent.AXIS_Z,MotionEvent.AXIS_RZ,MotionEvent.AXIS_RX,MotionEvent.AXIS_RY,MotionEvent.AXIS_HAT_X,
   MotionEvent.AXIS_HAT_Y,MotionEvent.AXIS_LTRIGGER,MotionEvent.AXIS_RTRIGGER,MotionEvent.AXIS_GAS,MotionEvent.AXIS_BRAKE)
 }
}

/** [saver] over the whole screen while it shows. As [MygsDream], it turns the TV off only while MyGS Launcher is a device admin. */
@Composable
internal fun OwnScreensaverLayer(saver:OwnScreensaver,l:LauncherSettings){
 // Composed as it starts, so it answers before the page's own.
 if(saver.since!=null||saver.backHeld)BackHandler{saver.wake()}
 val since=saver.since?:return
 val context=LocalContext.current
 val view=LocalView.current
 val turnOff=remember{if(Standby.active(context))LauncherSettings.turnOffMs(l.turnOffAfter)/saver.speed else 0L}
 // The on-screen keyboard lies over it and takes the keys that should end it.
 DisposableEffect(Unit){WindowInsetsControllerCompat((context as android.app.Activity).window,view).hide(WindowInsetsCompat.Type.ime());onDispose{}}
 // Held on only to count down to turning off: with that Off, the TV's own sleep time goes on.
 DisposableEffect(Unit){view.keepScreenOn=turnOff>0;onDispose{view.keepScreenOn=false}}
 DreamScreen(l,File(context.cacheDir,"art"),turnOff,since){Standby.lock(context)}
}
