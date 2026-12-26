package app.mygs.phone

import app.mygs.core.hosts.PairedHost
import app.mygs.core.library.Game
import app.mygs.core.library.Title
import app.mygs.core.stream.MatrixRequest
import app.mygs.receiver.PlayingDisplay
import app.mygs.ui.StreamMatrix
import org.json.JSONObject

/** The phone's stream test hook: a run goes through the phone's own Play. */
internal class PhoneMatrix(private val activity:PhoneActivity,private val app:PhoneApp,private val start:(Title,Game,JSONObject)->Unit):StreamMatrix(activity,app.model,app.player,"app.mygs.phone.STREAM_MATRIX"){
 // The phone plays with its own and each game's settings; a run cannot change them.
 override fun refuses(request:MatrixRequest)=if(request.saved.isNotEmpty()||request.mediaEncryption!=null)"unsupported saved_setting" else null
 override fun probe(screen:android.view.Display,codec:String,request:MatrixRequest)=
  if(!PlayingDisplay.canDecode(codec,request.preferences.hdr,request.width,request.height,request.fps))null
  else PlayingDisplay.probe(activity,screen,request.preferences,request.width to request.height,request.fps,PlayingDisplay.PHONE_RATES)
 override fun play(request:MatrixRequest,host:PairedHost,title:Title,game:Game,offered:JSONObject)=start(title,game,offered)
 override fun done()="done frames=${app.player.renderedFrameCount()}"
}
