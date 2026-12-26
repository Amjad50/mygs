package app.mygs.ui

import android.content.Context
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.IntrinsicSize
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import app.mygs.core.library.HostStatus
import app.mygs.core.library.LibraryModel
import app.mygs.core.library.sourceName
import app.mygs.core.panel.pageFeature
import app.mygs.core.settings.*
import app.mygs.core.updates.ClientUpdates
import app.mygs.receiver.DecodeSupport

// What the TV's and the phone's Settings share: the host's pages, About, store names and emulator logos.

/** The online hosts, id to name. */
fun LibraryModel.onlineHosts()=views.filter{it.status==HostStatus.ONLINE}.map{it.host.id to it.host.name}

/**
 * An app's Settings pages from the first online host ([form] "tv" or "phone"), else the last served or the bundled ones:
 * the host decides the rows, choices and defaults from this device's facts and values; this device keeps a device value where
 * it kept it before and applies the sounds and update checks at once.
 */
fun describedSettings(form:String,context:Context,model:LibraryModel,s:ClientSettings,support:()->DecodeSupport?,rates:List<Int>,sounds:Sounds,updates:()->ClientUpdates?,post:(()->Unit)->Unit):DescribedSettings{
 // Only for a page no host has served yet.
 val bundle by lazy{runCatching{context.assets.open("settings/$form.json").bufferedReader().use{it.readText()}}.getOrNull()}
 return DescribedSettings(form,model::pageFeature,model::onlineHosts,DescribedCache(context.getSharedPreferences("settings_pages",Context.MODE_PRIVATE)),s,
  {deviceFacts(support(),rates,s.lastCodec)},{id->bundledPage(bundle,id)},model::submit,post){key,_->
  when(key){
   "appearance.sounds"->{sounds.enabled=s.sounds;if(s.sounds)sounds.play(Cue.CONFIRM)}
   "appearance.sound_volume"->sounds.volume=s.volume/100f
   "updates.check_host"->updates()?.changeChecks(s.checkHostUpdates)
  }
 }
}

val ABOUT_POINTS=listOf(
 Triple(R.drawable.ic_library,"One library","Stores, emulators and your own installs, side by side."),
 Triple(R.drawable.ic_tv,"Play anywhere","On the host itself, or streamed to a TV, laptop or phone."),
 Triple(R.drawable.ic_zap,"No hassle","Choose a game and play. MyGS prepares everything else."),
 Triple(R.drawable.ic_settings,"One set of settings","Picture, streaming and emulator options, all in the same place."),
)

/** One fact about this device, drawn as a card: [value] is the fact and [detail] the line under it. */
class AboutFact(val icon:Int,val label:String,val value:String,val detail:String)
/** This device's own facts: the device ([deviceIcon] draws it), its screen, what it decodes and the group's hosts. */
fun aboutFacts(name:String,model:String,android:String,sup:DecodeSupport?,hosts:Int,online:Int,deviceIcon:Int=R.drawable.ic_tv)=listOf(
 AboutFact(deviceIcon,"Device",name,listOf(model,if(android.isBlank())"" else "Android $android").filter{it.isNotBlank()}.joinToString(" · ")),
 AboutFact(R.drawable.ic_monitor,"Screen",sup?.let(::screenText)?:"Unknown",sup?.let(::hdrText)?:""),
 AboutFact(R.drawable.ic_cpu,"Decoder",sup?.let(::codecNames)?:"Unknown",sup?.let{"Up to ${it.maxFps} frames a second"}?:""),
 AboutFact(R.drawable.ic_laptop,"Hosts","$hosts in the group","$online online"),
)
/** A source as About names it: the desktop's names (storeIdentity.ts), one for each mark. */
fun aboutSourceName(source:String)=when(storeLogo(source)){
 R.drawable.store_steam->"Steam";R.drawable.store_epicgames->"Epic Games";R.drawable.store_kytyps5->"KytyPS5"
 else->if(source=="local")"Added by you" else sourceName(source)
}
/** Where the library's games come from, once each by name (the desktop's "Your games come from"). */
fun aboutSources(sources:List<String>)=sources.filter{it.isNotBlank()}.distinctBy(::aboutSourceName).sortedBy(::aboutSourceName).take(8)

/** An emulator's own logo, for the two that have one here; the others show the package icon. */
fun emulatorLogo(id:String):Int? =storeLogo(id)

/** The installed app's version. */
@Composable
fun appVersion():String{
 val context=LocalContext.current
 return remember{runCatching{context.packageManager.getPackageInfo(context.packageName,0).versionName}.getOrNull()?:""}
}

/** [AboutBody]'s type and room in each app: a part's [label], a card ([chip] is its round icon, [note] a fact's name), a game source and a credit; [gap] is the room inside and between the small ones. */
class AboutSizes(
 val label:TextStyle,val partGap:Dp,
 val cardGap:Dp,val cardPad:PaddingValues,val cardLines:Dp,val chip:Dp,val chipGap:Dp,val note:TextStyle,val text:TextStyle,val textLines:Int,
 val gap:Dp,val source:TextStyle,val sourceIcon:Dp,val sourceGap:Dp,val credit:TextStyle,val license:TextStyle,val creditPad:PaddingValues,
)

/** About under its head: what MyGS is in four points, [device]'s own facts ("This TV"), where the games come from, what the app is built with and its license. */
@Composable
fun AboutBody(model:LibraryModel,sup:DecodeSupport?,device:String,icon:Int,z:AboutSizes,columns:Int=4,credits:Int=columns){
 val context=LocalContext.current;val views=model.views;val titles=model.titles
 val name=remember{runCatching{android.provider.Settings.Global.getString(context.contentResolver,"device_name")}.getOrNull()?.takeIf{it.isNotBlank()}?:android.os.Build.MODEL?:""}
 val facts=aboutFacts(name,listOfNotNull(android.os.Build.MANUFACTURER,android.os.Build.MODEL).joinToString(" "),android.os.Build.VERSION.RELEASE?:"",sup,views.size,views.count{it.status==HostStatus.ONLINE},icon)
 val sources=remember(titles){aboutSources(titles.flatMap{t->t.copies.map{it.source}})}
 AboutCards(ABOUT_POINTS.map{(mark,title,text)->AboutFact(mark,"",title,text)},columns,z)
 AboutPart(device,z){AboutCards(facts,columns,z)}
 if(sources.isNotEmpty())AboutPart("Your games come from",z){
  sources.chunked(columns).forEach{line->Row(horizontalArrangement=Arrangement.spacedBy(z.sourceGap)){line.forEach{s->
   Row(verticalAlignment=Alignment.CenterVertically,horizontalArrangement=Arrangement.spacedBy(z.gap)){SourceMark(s,Modifier.size(z.sourceIcon));CText(aboutSourceName(s),z.source,maxLines=2)}
  }}}
 }
 AboutPart("Built with",z){
  ABOUT_CREDITS.chunked(credits).forEach{line->Row(horizontalArrangement=Arrangement.spacedBy(z.gap)){line.forEach{(part,license)->
   Row(Modifier.clip(RoundedCornerShape(LocalControls.current.sizes.radius)).background(MygsColors.Surface).padding(z.creditPad),verticalAlignment=Alignment.CenterVertically,horizontalArrangement=Arrangement.spacedBy(z.gap)){
    CText(part,z.credit,maxLines=2);CText(license,z.license,maxLines=2)
   }
  }}}
 }
 CText("Open source under the MIT license. Made by MyGS contributors.",z.note,maxLines=2)
}

/** A titled part of About: the desktop's small capital label over what it names. */
@Composable
private fun AboutPart(label:String,z:AboutSizes,content:@Composable ()->Unit)=
 Column(Modifier.fillMaxWidth(),horizontalAlignment=Alignment.CenterHorizontally,verticalArrangement=Arrangement.spacedBy(z.partGap)){CText(label.uppercase(),z.label);content()}

/** Cards as high as the highest in their row: an icon in an accent chip, a fact's name above its value, then a title and a line or two. */
@Composable
private fun AboutCards(cards:List<AboutFact>,columns:Int,z:AboutSizes)=cards.chunked(columns).forEach{line->
 Row(Modifier.fillMaxWidth().height(IntrinsicSize.Min),horizontalArrangement=Arrangement.spacedBy(z.cardGap)){line.forEach{f->
  val c=LocalControls.current.sizes;val shape=RoundedCornerShape(c.cardRadius)
  Column(Modifier.weight(1f).fillMaxHeight().clip(shape).background(MygsColors.Surface).border(1.dp,MygsColors.Line,shape).padding(z.cardPad),
   horizontalAlignment=Alignment.CenterHorizontally,verticalArrangement=Arrangement.spacedBy(z.cardLines)){
   Box(Modifier.padding(bottom=z.chipGap).size(z.chip).clip(CircleShape).background(MygsColors.AccentSoft),contentAlignment=Alignment.Center){SettingIcon(f.icon,z.chip/2,MygsColors.Accent)}
   if(f.label.isNotEmpty())CText(f.label,z.note)
   // Row size: the longest title and a fact such as three codec names stay on one line in a quarter of the TV's page.
   CText(f.value,c.row.copy(fontWeight=FontWeight.SemiBold,textAlign=TextAlign.Center),maxLines=2)
   if(f.detail.isNotEmpty())CText(f.detail,z.text.copy(textAlign=TextAlign.Center),maxLines=z.textLines)
  }
 }}
}
