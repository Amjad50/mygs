package app.mygs.core.library

import org.json.JSONObject

/** One game as one host reports it (`GET /mygs/v1/library`). */
data class Game(
 val hostId:String,val id:String,val name:String,val titleKey:String,
 val installed:Boolean,val ready:Boolean,val running:Boolean,val source:String,val hasLogo:Boolean,
 val sourceId:String="",
 /** About rows for the game page. */
 val facts:GameFacts=GameFacts(),
 /** "demo" or "test" for a demo or a test build; a demo's full game is `parentId` in the same store. */
 val variantKind:String="",val parentId:String="",
 /** What a game information source matched it to: games with the same one are one title. */
 val identityKey:String="",
 /** The edition words the host cut from the name ("Remastered"). */
 val edition:String="",
 /** The owner's marks, kept by the host; [marks] is false for a host from before them. */
 val favorite:Boolean=false,val hidden:Boolean=false,val marks:Boolean=false,
 /** When the host last started it, unix seconds; 0 when unknown or a host from before it. */
 val lastPlayed:Long=0,
 /** The extension a game runs through and its badge key (16 lowercase hex), drawn as the cover's source mark; empty when none. */
 val extension:String="",val extensionBadge:String="",
 /** The host's play record (`play_secs`, `play_status`, `play_rating`): 0 or empty when none. */
 val playSecs:Long=0,val playStatus:String="",val playRating:Int=0,
 /** Protocol 3: `needs_input`, `not_built`, `built` or `stale`; the input's label ([needs]); a newer version; empty when none. */
 val installState:String="",val needs:String="",val updateAvailable:String="",
 /** The game's store has an update for it (`store_update`): the host applies it when Play starts the game. */
 val storeUpdate:Boolean=false,
 /** The host's New mark (`new`): a download, install or update finished that the owner has not looked at yet. */
 val isNew:Boolean=false,
 /** The host's For you score. Older hosts and snapshots default to zero. */
 val forYou:Double=0.0,
 /** The host's own desktop is playing this copy (`local_running`). */
 val playedOnHost:Boolean=false,
 /** Registry id and available install operations advertised by the host. */
 val store:String?=null,val installCapabilities:List<String> = emptyList(),
 /** The group's now-playing entry for this copy; [nowKnown] once a host served the table, which then decides [isPlaying]. */
 val now:NowPlaying?=null,val nowKnown:Boolean=false,
 /** The host's family keys: games sharing one are listed side by side; empty from an older host. */
 val family:List<String> = emptyList(),
 /** Its extension may ask something before Play (`asks`). */
 val asks:Boolean=false,
 /** An earlier MyGS left this copy's files on the host (`found`), which Download uses; [foundSignIn]: its store's sign-in there comes first. */
 val found:Boolean=false,val foundSignIn:Boolean=false,
){
 val isPlaying get()=if(nowKnown)now!=null else running||playedOnHost
 /** On its host, but it waits for an input or its build. A stale build still plays. */
 val needsSetup get()=!installed&&(installState=="needs_input"||installState=="not_built")
}

/** A game once across hosts: the same title on two hosts is one tile. [family] is the key of its family's first title. */
data class Title(val key:String,val name:String,val copies:List<Game>,val family:String=key){
 /** The copy Play uses ([playsFirst]). */
 fun best(playFirst:List<String> = emptyList(),online:(String)->Boolean)=playsFirst(copies,playFirst,online)
 /** Favorite and Hide act on every copy; a title with one marked copy is marked. */
 val favorite get()=copies.any{it.favorite}
 val hidden get()=copies.any{it.hidden}
 val running get()=copies.any{it.isPlaying}
 val isNew get()=copies.any{it.isNew}
 val ready get()=copies.any{it.ready}
 val installed get()=copies.any{it.installed}
 /** Whether a copy from [source] is installed: its logo on the cover has its colour then. */
 fun installedFrom(source:String)=copies.any{it.source==source&&it.installed}
 /** As recent as its latest copy; 0 when none was played. */
 val lastPlayed get()=copies.maxOfOrNull{it.lastPlayed}?:0L
 val forYou get()=copies.maxOfOrNull{it.forYou}?:0.0
 /** Its copies' play time together, and the highest rating of any copy. */
 val playSecs get()=copies.sumOf{it.playSecs}
 val playRating get()=copies.maxOfOrNull{it.playRating}?:0
}

/** The games of a library answer and whether its host is busy. */
fun parseLibrary(hostId:String,body:String):Pair<List<Game>,Boolean> {
 val json=JSONObject(body);val list=json.getJSONArray("games")
 val games=(0 until minOf(list.length(),5000)).mapNotNull{i->
  val g=list.optJSONObject(i)?:return@mapNotNull null
  val id=g.optString("id");if(id.length!=64||!id.all{it in '0'..'9'||it in 'a'..'f'})return@mapNotNull null
  Game(hostId,id,g.optString("name",id.take(8)),g.optString("title_key"),g.optBoolean("installed"),
   g.optBoolean("launch_ready"),g.optBoolean("running"),g.optString("source"),g.optBoolean("logo"),g.optString("source_id"),parseFacts(g),
   g.optString("variant_kind"),g.optString("parent_id"),g.optString("identity_key"),g.optString("edition"),
   g.optBoolean("favorite"),g.optBoolean("hidden"),g.has("favorite"),g.optLong("last_played",0).coerceAtLeast(0),
   g.optString("extension"),g.optString("extension_badge").takeIf{k->k.length==16&&k.all{it in '0'..'9'||it in 'a'..'f'}}.orEmpty(),
   playSecs=g.optLong("play_secs",0).coerceAtLeast(0),playStatus=g.optString("play_status").take(16),
   playRating=g.optInt("play_rating",0).takeIf{it in 1..5}?:0,
   installState=g.optString("install_state").take(16),needs=g.optString("needs").take(80),
   updateAvailable=g.optString("update_available").take(64),storeUpdate=g.optBoolean("store_update"),isNew=g.optBoolean("new"),
   forYou=g.optDouble("for_you",0.0).takeIf{it.isFinite()&&it>0.0}?:0.0,playedOnHost=g.optBoolean("local_running"),
   store=g.opt("store") as? String,asks=g.optBoolean("asks"),
   found=g.optJSONObject("found")!=null,foundSignIn=g.optJSONObject("found")?.optBoolean("sign_in")==true,
   family=g.optJSONArray("family")?.let{keys->(0 until minOf(keys.length(),8)).mapNotNull{keys.opt(it) as? String}}.orEmpty(),
   installCapabilities=g.optJSONArray("install_capabilities")?.let{ops->
    (0 until ops.length()).mapNotNull{ops.opt(it) as? String}
   }.orEmpty())
 }
 return games to json.optBoolean("pc_busy")
}
