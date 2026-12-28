package app.mygs.receiver.tv

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class ScreensaverTest {
 @Test fun stagesFollowTheTimings(){
  assertEquals(DreamStage.SLIDESHOW,dreamStage(0));assertEquals(DreamStage.DIMMED,dreamStage(DIM_AFTER_MS))
  assertEquals(10*60_000L,BLACK_AFTER_MS)
  assertEquals(DreamStage.DIMMED,dreamStage(BLACK_AFTER_MS-1));assertEquals(DreamStage.ALWAYS_ON,dreamStage(BLACK_AFTER_MS))
 }
 @Test fun theFadeTakesTheLastFiveSecondsBeforeBlack(){
  assertEquals(0.25f,dimAt(0));assertEquals(0.7f,dimAt(DIM_AFTER_MS))
  assertEquals(0.7f,dimAt(BLACK_AFTER_MS-5_001));assertEquals(1f,dimAt(BLACK_AFTER_MS-5_000))
 }
 @Test fun driftGoesToAndFroByOneStepAMinute(){assertEquals(listOf(-8,-4,0,4,8,4,0,-4,-8),(0..8).map{driftDp(it*60_000L)})}
 private val frame=1/60f
 @Test fun theClockGoesToTheCentreThenLeavesItGently(){
  val p=OledPath(8f,27f)
  assertEquals(8f,p.x);assertEquals(8f,p.y)
  var last=p.x
  repeat(91){p.step(frame,700f,400f);assertTrue(p.x<=last&&p.x>=0f);assertEquals(p.x,p.y);last=p.x}
  assertEquals(0f,p.x)
  // Never faster than the frame before by more than a trace, up to its full speed.
  var way=0f
  repeat(300){val x=p.x;p.step(frame,700f,400f);val now=p.x-x;assertTrue(now>=way-0.001f&&now-way<0.01f);way=now}
  assertEquals(27f*frame,way,0.001f)
 }
 @Test fun everyFrameBetweenTwoEdgesIsOnOneStraightLine(){
  val p=OledPath(0f,27f);repeat(400){p.step(frame,700f,400f)}
  var bounces=0;var frames=0
  // An hour, at an uneven pace.
  repeat(216_000){i->
   val x=p.x;val y=p.y;val dt=if(i%7==0)frame*2 else frame
   p.step(dt,700f,400f)
   assertTrue(kotlin.math.abs(p.x)<=700f&&kotlin.math.abs(p.y)<=400f)
   if(kotlin.math.abs(p.x)==700f||kotlin.math.abs(p.y)==400f)bounces++
   else{frames++;assertEquals(27f*dt,kotlin.math.abs(p.x-x),0.001f);assertEquals(27f*0.7f*dt,kotlin.math.abs(p.y-y),0.001f)}
  }
  assertTrue(bounces in 50..300);assertTrue(frames>215_000)
 }
 @Test fun aNewMinutesWidthMovesNothingButAnEdge(){
  val p=OledPath(0f,27f);repeat(1200){p.step(frame,700f,400f)}
  val x=p.x;p.step(frame,680f,400f);assertEquals(x+27f*frame,p.x,0.001f)
  // No room at all: it stays in the middle, and goes on once there is some.
  p.step(frame,-5f,-5f);assertEquals(0f,p.x);p.step(frame,700f,400f);assertTrue(p.x!=0f)
 }
 @Test fun slidesAreTheCachedBackgroundsOnly(){
  val art=kotlin.io.path.createTempDirectory().toFile();val host=java.io.File(art,"h").apply{mkdirs()}
  listOf("g1-background","g1-background.etag","g1-backdrop","g2-cover","g3-backdrop","g4-background.tmp").forEach{java.io.File(host,it).writeText("x")}
  assertEquals(listOf("g1-background","g3-backdrop"),cachedBackgrounds(art).map{it.name})
  art.deleteRecursively()
 }
 @Test fun glowFadesToNothingAtItsOwnEdge(){
  val a=GLOW_STOPS.map{it.second.alpha};val at=GLOW_STOPS.map{it.first}
  assertEquals(0f,at.first());assertEquals(1f,at.last());assertEquals(0f,a.last())
  org.junit.Assert.assertTrue(a.zipWithNext().all{(x,y)->y<=x})
  // The clock's corners fall inside the oval, so the darker middle covers the text.
  val (rx,ry)=glowRadii(600f,300f)
  org.junit.Assert.assertTrue((300f/rx)*(300f/rx)+(150f/ry)*(150f/ry)<1f)
 }
}
