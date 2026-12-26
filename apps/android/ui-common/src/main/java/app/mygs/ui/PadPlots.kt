package app.mygs.ui

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.PathEffect
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.repeatOnLifecycle
import app.mygs.core.pads.DRIFT_LIMIT
import app.mygs.core.pads.PadButton
import app.mygs.core.pads.PadReading
import app.mygs.core.pads.PadTest
import app.mygs.core.pads.SECTORS
import app.mygs.core.pads.circularity
import app.mygs.core.settings.Choice
import java.util.Locale
import kotlinx.coroutines.delay
import kotlin.math.PI
import kotlin.math.cos
import kotlin.math.sin

// Shared by the TV and phone controller test pages.

/** The light bar colours; the first is lit when the page opens. */
val PAD_LIGHTS=listOf(Choice(0x3b82f6,"Blue"),Choice(0xef4444,"Red"),Choice(0x22c55e,"Green"),Choice(0xec4899,"Pink"),Choice(-1,"Off"))

/** Stick [n]'s plot: the reached circle, the recent trail and the live position; [live] is read while drawing. */
@Composable
fun StickPlot(n:Int,test:PadTest,live:()->PadReading,modifier:Modifier){
 val s=test.sticks[n]
 Canvas(modifier){
  // Full reach at 40% of the plot from its centre, as on the desktop.
  val c=Offset(size.width/2,size.height/2);val R=size.width*0.4f
  fun at(x:Float,y:Float)=c+Offset(x*R,y*R)
  drawCircle(MygsColors.Line,R,c,style=Stroke(1.5f,pathEffect=PathEffect.dashPathEffect(floatArrayOf(4f,4f))))
  drawCircle(MygsColors.Line.copy(alpha=0.6f),R/2,c,style=Stroke(1f))
  drawLine(MygsColors.Line.copy(alpha=0.6f),Offset(c.x-R,c.y),Offset(c.x+R,c.y),1f)
  drawLine(MygsColors.Line.copy(alpha=0.6f),Offset(c.x,c.y-R),Offset(c.x,c.y+R),1f)
  val r=live()
  val reach=Path();var first=true
  s.reach.forEachIndexed{i,v->if(v>0){val a=((i+0.5)/SECTORS*2*PI-PI);val p=at((cos(a)*v).toFloat(),(sin(a)*v).toFloat());if(first)reach.moveTo(p.x,p.y) else reach.lineTo(p.x,p.y);first=false}}
  if(!first){reach.close();drawPath(reach,MygsColors.Ok.copy(alpha=0.1f));drawPath(reach,MygsColors.Ok,style=Stroke(1.5f))}
  val trail=Path();s.trail.forEachIndexed{i,(x,y)->val p=at(x,y);if(i==0)trail.moveTo(p.x,p.y) else trail.lineTo(p.x,p.y)}
  drawPath(trail,MygsColors.Accent.copy(alpha=0.55f),style=Stroke(1.2f))
  drawCircle(MygsColors.Foreground,4f,at(r.axes[n*2].coerceIn(-1f,1f),r.axes[n*2+1].coerceIn(-1f,1f)))
 }
}

/** The test page's sizes in each app. [figure] draws a stick's position, [note] what is measured under it, [none] a value not measured yet. */
class PadTestSizes(
 val cardPad:Dp,val cardTitle:TextStyle,val key:Dp,val keysTop:Dp,val keyRows:Dp,val stick:Dp,val stickLines:Dp,val gap:Dp,
 val figure:TextStyle,val note:TextStyle,val bar:Dp,val name:Dp,val travel:TextStyle,val travelWidth:Dp,val none:String,
 /** Where a trigger let go, after its peak. */
 val release:Boolean,
)

/**
 * The live test of the attached controller [id] while its page shows: [monitor] fills [test], and [reading] gets what the text
 * shows, ten times a second while the app is in front. Holding East (Circle or B) finishes it: the controller navigates again, from [start].
 */
@Composable
fun LocalPadTest(monitor:LocalPadMonitor,id:Int,test:PadTest,start:FocusRequester,post:(()->Unit)->Unit,reading:(PadReading)->Unit){
 val hold=remember<(Int)->Unit>(id){{i->if(i==PadButton.EAST){monitor.finish();post{runCatching{start.requestFocus()}}}}}
 // The monitor is this page's while it holds [hold]: a page still on its way out leaves a newer one's monitor alone.
 DisposableEffect(id){
  monitor.deviceId=id;monitor.onHold=hold
  onDispose{if(monitor.onHold===hold)monitor.reset()}
 }
 // Reset swaps the findings without taking the monitor down.
 SideEffect{if(monitor.onHold===hold)monitor.test=test}
 val lifecycle=LocalLifecycleOwner.current.lifecycle
 LaunchedEffect(Unit){lifecycle.repeatOnLifecycle(Lifecycle.State.STARTED){while(true){reading(monitor.reading);delay(100)}}}
}

/** One measuring card: title and what it found so far, then its content. */
@Composable
fun PadTestCard(title:String,verdict:String,z:PadTestSizes,content:@Composable ()->Unit){
 val c=LocalControls.current.sizes
 Column(Modifier.fillMaxWidth().clip(RoundedCornerShape(c.cardRadius)).background(MygsColors.Surface).padding(z.cardPad),verticalArrangement=Arrangement.spacedBy(6.dp)){
  Row{
   CText(title,z.cardTitle);Spacer(Modifier.weight(1f))
   CText(verdict,c.caption.copy(color=when(verdict){"Not tested"->MygsColors.Muted;"Possible drift","Stops short of 100%"->MygsColors.Warn;else->MygsColors.Ok}))
  }
  content()
 }
}

/** Buttons pressed at least once: a bar each, green once pressed, accent while held. */
@OptIn(ExperimentalLayoutApi::class)
@Composable
fun PadChecklist(buttons:List<Int>,names:List<String>,r:PadReading,test:PadTest,z:PadTestSizes){
 val c=LocalControls.current.sizes
 Row{
  CText("Buttons pressed",c.caption);Spacer(Modifier.weight(1f))
  CText("${test.testedCount(buttons)} / ${buttons.size}",c.caption.copy(color=MygsColors.Foreground,fontWeight=FontWeight.SemiBold))
 }
 FlowRow(Modifier.padding(top=z.keysTop),horizontalArrangement=Arrangement.spacedBy(4.dp),verticalArrangement=Arrangement.spacedBy(z.keyRows)){
  buttons.forEach{i->
   val on=(r.buttons.getOrNull(i)?:0f)>0.5f
   Column(Modifier.width(z.key),horizontalAlignment=Alignment.CenterHorizontally){
    Spacer(Modifier.fillMaxWidth().height(5.dp).clip(RoundedCornerShape(3.dp)).background(if(on)MygsColors.Accent else if(test.tested[i])MygsColors.Ok else MygsColors.Line))
    CText(names[i],c.hint.copy(color=if(test.tested[i])MygsColors.Foreground else MygsColors.Muted))
   }
  }
 }
}

/** Stick [n]: its plot, position, circularity error and drift. */
@Composable
fun PadStick(n:Int,test:PadTest,live:()->PadReading,shown:PadReading,z:PadTestSizes){
 val s=test.sticks[n];val c=LocalControls.current.sizes
 Row(horizontalArrangement=Arrangement.spacedBy(z.gap),verticalAlignment=Alignment.CenterVertically){
  StickPlot(n,test,live,Modifier.size(z.stick).clip(RoundedCornerShape(c.radius)).background(MygsColors.Background))
  Column(verticalArrangement=Arrangement.spacedBy(z.stickLines)){
   CText(if(n==0)"Left" else "Right",c.caption)
   // Kept left to right, so in Arabic a minus stays before its number.
   CText("\u2066%.2f, %.2f\u2069".format(Locale.ROOT,shown.axes[n*2],shown.axes[n*2+1]),z.figure)
   CText("Error "+(circularity(s)?.let{"%.1f%%".format(Locale.ROOT,it*100)}?:z.none),z.note)
   val drift=s.drift
   CText("Drift "+(drift?.let{"%.3f".format(Locale.ROOT,it)}?:z.none),z.note.copy(color=when{drift==null->MygsColors.Muted;drift>DRIFT_LIMIT->MygsColors.Warn;else->MygsColors.Ok}))
  }
 }
}

/** Trigger [n] ([name]): how far it is pressed, with a mark at its peak. */
@Composable
fun PadTrigger(name:String,n:Int,test:PadTest,shown:PadReading,z:PadTestSizes){
 val t=test.triggers[n];val v=shown.buttons[PadButton.LT+n].coerceIn(0f,1f)
 fun pct(x:Float)="${(x*100).toInt()}%"
 val peak="Peak ${if(t.peak>0)pct(t.peak) else z.none}"
 Row(verticalAlignment=Alignment.CenterVertically,horizontalArrangement=Arrangement.spacedBy(z.gap)){
  CText(name,LocalControls.current.sizes.row.copy(fontWeight=FontWeight.SemiBold),Modifier.width(z.name))
  Canvas(Modifier.weight(1f).height(z.bar).clip(RoundedCornerShape(z.bar/2)).background(MygsColors.Background)){
   drawRect(MygsColors.Accent,size=Size(size.width*v,size.height))
   if(t.peak>0)drawRect(MygsColors.Warn,Offset(size.width*t.peak-2f,0f),Size(2f,size.height))
  }
  CText(pct(v),z.travel,Modifier.width(z.travelWidth))
  CText(if(z.release)"$peak · Release ${t.release?.let(::pct)?:z.none}" else peak,z.note)
 }
}
