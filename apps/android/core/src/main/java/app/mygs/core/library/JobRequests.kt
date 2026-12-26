package app.mygs.core.library

import org.json.JSONObject

/** Uninstall is offered when the host lists it for an installed copy on an online host that is not playing it and has no unfinished job for it; a failed job does not block it. */
fun canUninstall(game:Game,job:GameJob?,online:Boolean)=
 game.installed&&"uninstall" in game.installCapabilities&&!game.isPlaying&&job?.isFinished()!=false&&online

/** The body that names [game] to its store's jobs. A host from before the store field still takes the source name. */
internal fun storeGame(game:Game):JSONObject=JSONObject().put("store",game.store?.takeIf{it.isNotEmpty()}?:game.source).put("id",game.sourceId)

/** The paired uninstall route and body for [game]. */
fun uninstallRequest(game:Game)="/mygs/v1/jobs/uninstall" to storeGame(game)

/**
 * The feature route and body for a control offered by the current job record. A cancel keeps the files, so Download or Retry
 * goes on where it stopped; only an extension's install keeps nothing, as on the desktop (downloads.rs `act`).
 */
fun jobActionRequest(job:GameJob,action:String):Pair<String,JSONObject>? {
 if(job.id.isEmpty())return null
 val actions=coverJobActions(job)
 val offered=when(action){
  "pause"->actions.toggle=="Pause"
  "resume"->actions.toggle=="Resume"||actions.toggle=="Retry"
  "cancel"->actions.cancel
  else->false
 }
 if(!offered)return null
 val body=JSONObject()
 if(action=="cancel")body.put("keepData",job.kind!="extension-install")
 return if(job.kind=="extension"&&action=="cancel")"/mygs/v1/jobs/${job.id}/cancel" to body
 else "/mygs/v1/jobs/$action" to body.put("id",job.id)
}
