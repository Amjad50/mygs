package app.mygs.receiver.tv

import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class CoveredScreenTest {
 @Test fun onlyAnOpenOpaqueLayerAllTheWayInHidesTheScreen(){
  assertTrue(coversScreen(open=true,progress=1f))
  assertFalse(coversScreen(open=true,progress=0.99f))
  // Closed by a result or the Home button: the screen is back at once, before the layer has gone.
  assertFalse(coversScreen(open=false,progress=1f))
  // No frosted copy, or one still fading in: the dim lets the screen through.
  assertFalse(coversScreen(open=true,progress=1f,frost=0f))
  assertFalse(coversScreen(open=true,progress=1f,frost=0.5f))
 }

 @Test fun oneOfSeveralLayersIsEnough(){
  val nav=TvNav();var search=true;var shortcuts=true
  assertFalse(nav.covered())
  val under={search};val over={shortcuts}
  nav.covers+=under;nav.covers+=over
  assertTrue(nav.covered())
  shortcuts=false;assertTrue(nav.covered())
  nav.covers-=over;assertTrue(nav.covered())
  search=false;assertFalse(nav.covered())
 }
}
