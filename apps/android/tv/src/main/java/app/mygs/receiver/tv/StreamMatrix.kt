package app.mygs.receiver.tv

import android.content.Context
import android.content.Intent
import android.util.Log
import app.mygs.core.hosts.PairedHost
import app.mygs.core.library.Game
import app.mygs.core.library.Title
import app.mygs.core.stream.MatrixRequest
import app.mygs.receiver.LatencyProfile
import app.mygs.receiver.PlayingDisplay
import org.json.JSONObject
import app.mygs.core.stream.FOLLOW_GAME
import app.mygs.core.stream.parseResolution
import app.mygs.core.stream.RESOLUTION_KEY
import app.mygs.receiver.DecoderOptions
import app.mygs.ui.StreamMatrix as SharedMatrix

/** The live request the overlay's Resolution row sends for [value] ("WxH" or "follow"), or null when it is not one. */
internal fun liveResolution(value:String):JSONObject?{
 val mode=if(value=="follow")FOLLOW_GAME else value.takeIf{parseResolution(it)!=null}?:return null
 return JSONObject().put(RESOLUTION_KEY,mode)
}

/** The TV's stream test hook: a run also sets saved settings and media encryption, and changes the resolution live. */
internal class StreamMatrix(private val activity:TvActivity,private val app:TvApp):SharedMatrix(activity,app.model,app.player,"app.mygs.receiver.STREAM_MATRIX"){
 private var restore:(()->Unit)?=null
 var display:JSONObject?=null;private set

 override fun onReceive(context:Context,intent:Intent){
  // "resolution" picks the Resolution row's value live, as the overlay does; "follow" is Follow the game.
  val resolution=intent.getStringExtra("resolution")
  if(resolution==null||intent.hasExtra("list"))return super.onReceive(context,intent)
  val values=liveResolution(resolution)
  if(values==null||!launched||!app.player.active)return
  val sent=app.player.applyLive(values)
  Log.i(TAG,"MyGS matrix_resolution $resolution ${if(sent)"sent" else "refused"}")
 }

 override fun probe(screen:android.view.Display,codec:String,request:MatrixRequest)=
  if(!PlayingDisplay.canDecode(codec,false,request.width,request.height,request.fps))null
  else PlayingDisplay.probe(activity,screen,request.preferences,request.width to request.height,request.fps)
   ?.apply{request.mediaEncryption?.let{put("media_encryption",it)}}

 override fun play(request:MatrixRequest,host:PairedHost,title:Title,game:Game,offered:JSONObject){
  display=offered
  // The player screen reads these from Settings; the run sets them and stop() puts the owner's back.
  val s=app.ui.settings
  app.playSettings=s
  val (latency,pacing,refresh)=listOf(s.latency,s.framePacing,s.matchRefreshMode)
  val rate=DecoderOptions.operatingRate
  restore={s.changeLatency(latency);s.changeFramePacing(pacing);s.changeMatchRefresh(refresh);DecoderOptions.operatingRate=rate}
  s.changeLatency(request.saved["latency"]?:"low")
  request.saved["frame_pacing"]?.let(s::changeFramePacing)
  request.saved["match_refresh"]?.let{s.changeMatchRefresh(if(it=="on")"match" else "off")}
  // Not a setting any more: the matrix still measures it.
  request.saved["decoder_operating_rate"]?.let{DecoderOptions.operatingRate=it=="on"}
  // A matrix run has no restart: its picture is the run's own, not Settings'.
  app.player.relaunch=null
  app.player.start(host,title,game,offered,latency=LatencyProfile.parse(s.latency),matrixDiagnostics=true)
 }

 override fun stopped(){restore?.invoke();restore=null;display=null}
}
