package app.mygs.ui

import org.junit.Assert.assertEquals
import org.junit.Test

class PlayingRingTest {
 @Test fun ringBreathesFromFullToLowAndBack(){
  assertEquals(1f,ringAlpha(0f),1e-6f)
  assertEquals(RING_LOW,ringAlpha(0.5f),1e-6f)
  assertEquals(1f,ringAlpha(1f),1e-6f)
  assertEquals((1f+RING_LOW)/2,ringAlpha(0.25f),1e-6f)
 }
 /** Lights change about 30 times a second, all at the same moments, and still pass through their whole loop. */
 @Test fun lightsStepTogetherOnOneClock(){
  val changes={loop:Int->(0L until 1000L).filter{it>0&&lightPhase(it,loop)!=lightPhase(it-1,loop)}}
  assertEquals(30,changes(RING_LOOP_MS).size)
  assertEquals(changes(RING_LOOP_MS),changes(1400))
  val phases=(0L until RING_LOOP_MS.toLong()).map{lightPhase(it,RING_LOOP_MS)}
  assertEquals(0f,phases.first(),1e-6f);org.junit.Assert.assertTrue(phases.last()>0.97f)
 }
}
