package app.mygs.receiver.tv

import androidx.compose.foundation.Image
import androidx.compose.foundation.ScrollState
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.focusProperties
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.em
import androidx.compose.ui.unit.sp
import app.mygs.receiver.DecodeSupport
import app.mygs.ui.R
import app.mygs.core.emulator.*
import app.mygs.core.library.*
import app.mygs.core.panel.*
import app.mygs.core.settings.*
import app.mygs.core.stream.*
import app.mygs.ui.*
import app.mygs.receiver.BuildConfig

// What each Settings category holds on the TV. The names, groups and help follow the desktop
// (core/src/settings_registry.rs); only what a
// receiver decides is here.

/** One row: [key] is unique on the screen. */
class SettingItem(val key:String,val info:SettingInfo,val row:@Composable (Modifier)->Unit)
/** A titled group of rows with the desktop's icon; [logo] keeps the icon's own colours; [heading] draws a page section's own heading instead. */
class SettingGroup(
 val id:String,val title:String,val icon:Int?,val items:List<SettingItem>,val logo:Boolean=false,
 val heading:(@Composable ()->Unit)?=null,
)
/** A shared row drawn with the TV's controls. */
fun RowSpec.tv()=SettingItem(key,info){m->SpecControl(this,m)}
/** Left has nothing left to change on this row: a choice on its first value, a switch that is off, a slider at its minimum. */
fun RowSpec.leftAtStart()=when(this){
 is RowSpec.Pick<*> ->choices.indexOfFirst{it.value==value}<=0
 is RowSpec.Toggle->!value
 is RowSpec.Slider->value<=range.min
 else->false
}
fun RowGroup.tv()=SettingGroup(id,title,(icon as? GroupIcon.Section)?.id?.let(LAUNCHER_ICONS::get)?:icon.res(),rows.map{it.tv()},logo=icon.isLogo())
/** MyGS Launcher's Home sections, each with its own icon (the palette is App's). */
private val LAUNCHER_ICONS=mapOf("launcher:home" to R.drawable.ic_tv,
 "launcher:screensaver" to R.drawable.ic_timer,"launcher:hidden" to R.drawable.ic_eye_off)

/**
 * MyGS Launcher's Home settings; [names] (package to name, read off the main thread) names the hidden apps. [askAdmin]
 * asks to be a device admin and saves that Turn off after choice once granted.
 */
fun homePage(app:TvApp,context:android.content.Context,names:Map<String,String>,askAdmin:(String)->Unit={}):List<RowGroup>{
 val launcher=app.ui.settings.launcher
 fun open(action:String)={runCatching{context.startActivity(android.content.Intent(action))}.recoverCatching{context.startActivity(android.content.Intent(android.provider.Settings.ACTION_SETTINGS))};Unit}
 val admin=Standby.active(context)
 return launcherHomeRows(launcher,launcher.hiddenApps.map{it to (names[it]?:it)}.sortedBy{it.second.lowercase()},
  open(android.provider.Settings.ACTION_HOME_SETTINGS),
  open(android.provider.Settings.ACTION_DREAM_SETTINGS),
  turnOff=if(admin)launcher.turnOffAfter else "off",
  changeTurnOff={v->when{
   v=="off"->{Standby.remove(context);launcher.changeTurnOffAfter(v)}
   // Read now: opening Settings may just have given an unused right back.
   Standby.active(context)->launcher.changeTurnOffAfter(v)
   else->askAdmin(v)
  }},ownScreensaver=app.saver.used)
}

/** The categories the host describes on the TV, by page id (host-described UI stage 1). */
internal val SERVED_PAGES=setOf("app","picture","streaming")

/** The TV's Settings pages ([describedSettings]). */
fun tvDescribed(app:TvApp,context:android.content.Context)=describedSettings("tv",context.applicationContext,app.model,app.ui.settings,{app.support},emptyList(),app.ui.sounds,{app.updates},app.ui.post)

/** A served page with the rows the TV still draws itself where they stood: Automatic bitrate, the update install row. */
fun servedPage(app:TvApp,described:DescribedSettings,id:String)=withChrome(described.groups(id).orEmpty(),app.ui.settings,
 {v->app.ui.settings.changeAutoBitrate(v);described.changed(id,"streaming.bitrate")},updates=if(BuildConfig.UPDATES)app.updates?.group()?.rows.orEmpty() else null)

/** App: the served page, with the clock's date where MyGS Launcher has it on Home, then the device report. */
fun appPage(app:TvApp,described:DescribedSettings,copyReport:()->Unit)=servedPage(app,described,"app").map{g->
 if(HOME_APP||g.id!="app-look")g else RowGroup(g.id,g.title,g.icon,g.rows+showDateRow(app.ui.settings.launcher),g.advanced)}+deviceReportRows(copyReport)

/** The online hosts' extensions, or the selected extension's served groups. */
@Composable
fun extensionsPage(app:TvApp,pane:ExtensionPane,opened:()->Unit):List<SettingGroup> {
 val open=pane.open
 if(open==null)return pane.lists.filter{it.value.isNotEmpty()}.map{(host,list)->
  val hostName=app.model.host(host)?.name.orEmpty()
  SettingGroup("host:$host",hostName,R.drawable.ic_monitor,list.map{extension->
   val facts=listOf("Host" to hostName,"Version" to extension.version,"Status" to extension.status)
    .filter{it.second.isNotEmpty()}
   SettingItem(extensionRow(host,extension.id),SettingInfo(extension.name,"",facts)){modifier->
    LinkRow(extension.name,listOf(extension.version,extension.status).filter{it.isNotEmpty()}.joinToString(" · "),
     modifier,leading={EmulatorMark(extension.id)},onClick={pane.show(host,extension,opened)})
   }
  })
 }
 val page=pane.page?:return emptyList()
 val sections=pane.panelSections()
 val online=app.model.online(open.target.hostId)
 val assets=rememberPageAssets(app.art,open.target.hostId,page,sections,app.model.jobs(open.target.hostId),app.ui.post)
 return sections.map{section->
  val items=section.items.map{item->
   val key="${extensionRow(open.target.hostId,open.target.id)}:${section.id}:${item.id}"
   SettingItem(key,SettingInfo(item.label,item.help.orEmpty())){modifier->
    CompositionLocalProvider(LocalPageAssets provides assets){
     PageItemRow(item.lockedForPage(extensionItemLock(item,online)),page,modifier,
      onValue={pane.change(open.target,section,item,it)},onPress={pane.press(section,item,app::play)})
    }
   }
  }
  SettingGroup(section.id,section.title.orEmpty(),null,items,heading={
   CompositionLocalProvider(LocalPageAssets provides assets){PageSectionHeading(section)}
  })
 }
}

private val TV_ABOUT=AboutSizes(label=Tv.Caption.copy(fontWeight=FontWeight.Bold,letterSpacing=0.08.em),partGap=10.dp,
 cardGap=12.dp,cardPad=PaddingValues(horizontal=12.dp,vertical=14.dp),cardLines=4.dp,chip=44.dp,chipGap=6.dp,note=Tv.Caption,text=Tv.Caption.copy(lineHeight=17.sp),textLines=4,
 gap=8.dp,source=Tv.Row.copy(fontWeight=FontWeight.SemiBold),sourceIcon=22.dp,sourceGap=22.dp,credit=Tv.Row.copy(fontWeight=FontWeight.SemiBold),license=Tv.Caption.copy(fontWeight=FontWeight.SemiBold),creditPad=PaddingValues(horizontal=12.dp,vertical=8.dp))

/**
 * About, as the desktop's: one centred page across the whole width with no information column.
 * The MyGS mark with its glow, the name, the tagline and the build; what MyGS is; its four points
 * and this TV's own facts as cards with their icons; the stores the games come from with their
 * marks; what the app is built with. Nothing here takes focus: Settings' anchor scrolls [scroll] with Up and Down and
 * presses the update button with A, which looks focused ([armed]) meanwhile.
 */
@Composable
fun AboutPage(app:TvApp,sup:DecodeSupport?,scroll:ScrollState,modifier:Modifier=Modifier,armed:Boolean=false){
 Column(modifier.verticalScroll(scroll).padding(horizontal=8.dp,vertical=16.dp),horizontalAlignment=Alignment.CenterHorizontally,verticalArrangement=Arrangement.spacedBy(22.dp)){
  Column(horizontalAlignment=Alignment.CenterHorizontally,verticalArrangement=Arrangement.spacedBy(4.dp)){
   // The box with the name under it.
   // Its glow is one gradient drawn under it: no blur and no offscreen pass.
   Image(painterResource(R.drawable.mygs_box),null,Modifier.padding(bottom=10.dp).size(96.dp).drawBehind{
    val c=Offset(size.width/2,size.height*0.62f);val r=size.width*0.75f
    drawCircle(Brush.radialGradient(listOf(Tv.Accent.copy(alpha=0.35f),Color.Transparent),c,r),r,c)
   })
   Image(painterResource(R.drawable.start_wordmark),"MyGS",Modifier.padding(bottom=10.dp).height(38.dp))
   Txt("All your games in one place. Play them anywhere.",Tv.ItemTitle)
   Row(Modifier.padding(top=6.dp),verticalAlignment=Alignment.CenterVertically,horizontalArrangement=Arrangement.spacedBy(8.dp)){
    Txt("Version",Tv.Caption.copy(color=Tv.Foreground,fontWeight=FontWeight.Bold),Modifier.clip(CircleShape).background(Tv.Raised).padding(horizontal=8.dp,vertical=2.dp))
    Txt(appVersion(),Tv.Row.copy(color=Tv.Muted))
   }
   app.updates?.button()?.let{b->
    TvButton(b.label,{b.act?.invoke()},Modifier.padding(top=10.dp).focusProperties{canFocus=false},armed=armed)
    // Its line is there without words too, so nothing under it moves.
    Txt(b.note.orEmpty(),Tv.Caption)
   }
  }
  Column(Modifier.widthIn(max=620.dp),horizontalAlignment=Alignment.CenterHorizontally,verticalArrangement=Arrangement.spacedBy(10.dp)){
   ABOUT_STORY.forEach{Txt(it,Tv.Row.copy(color=Tv.Muted,lineHeight=21.sp,textAlign=TextAlign.Center),maxLines=4)}
  }
  AboutBody(app.model,sup,"This TV",R.drawable.ic_tv,TV_ABOUT,credits=3)
 }
}
