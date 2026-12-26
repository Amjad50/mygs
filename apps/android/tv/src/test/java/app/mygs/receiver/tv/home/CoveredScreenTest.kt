package app.mygs.receiver.tv

import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class CoveredScreenTest {
 @Test fun onlyAnOpaqueLayerAllTheWayInHidesTheScreen(){
  assertTrue(coversScreen(progress=1f))
  assertFalse(coversScreen(progress=0.99f))
  // No frosted copy, or one still fading in: the dim lets the screen through.
  assertFalse(coversScreen(progress=1f,frost=0f))
  assertFalse(coversScreen(progress=1f,frost=0.5f))
 }

 @Test fun oneOfSeveralOpenLayersIsEnough(){
  val nav=TvNav()
  // Closed, it hides nothing, whatever it draws on its way out: the screen is back at once.
  nav.search.covers={true};assertFalse(nav.layers.covered())
  nav.searchOpen=true;assertTrue(nav.layers.covered())
  nav.shortcutsOpen=true;assertTrue(nav.layers.covered())
  nav.searchOpen=false;assertFalse(nav.layers.covered())
  nav.shortcuts.covers={true};assertTrue(nav.layers.covered())
 }
}
