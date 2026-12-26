package app.mygs.receiver.tv

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class LayersTest {
 private val asked=mutableListOf<String>()
 private fun layer(name:String,over:Boolean=false,takes:()->Boolean={true})=Layer(over){asked+=name;takes()}
 private fun Layers.takes():String?{asked.clear();return if(back())asked.last() else null}

 @Test fun theNewestAnswersAndPassesOn(){
  val l=Layers();var shelf=true
  l.set(layer("home"),true);l.set(layer("shelf"){shelf},true);val tools=layer("tools");l.set(tools,true)
  assertEquals("tools",l.takes())
  l.set(tools,false);assertEquals("shelf",l.takes())
  shelf=false;assertEquals("home",l.takes());assertEquals(listOf("shelf","home"),asked)
 }

 /** A menu over a panel over a page, closed out of order: nobody's layer goes with another's. */
 @Test fun eachClosesAlone(){
  val l=Layers();val panel=layer("panel",over=true);val list=layer("list",over=true)
  l.set(layer("page"),true);l.set(panel,true);l.set(list,true)
  assertEquals("list",l.takes())
  l.set(panel,false);assertEquals("list",l.takes());assertTrue(l.over())
  l.set(list,false);assertEquals("page",l.takes());assertFalse(l.over())
 }

 /** The Shelf is composed again under the open search as the library changes: B still closes the search. */
 @Test fun whatLiesOverThePageComesFirstHoweverLateThePageCame(){
  val nav=TvNav();nav.search.back={nav.searchOpen=false;true}
  nav.searchOpen=true;nav.layers.set(layer("shelf"),true)
  nav.goBack();assertFalse(nav.searchOpen);assertTrue(asked.isEmpty())
  nav.goBack();assertEquals(listOf("shelf"),asked)
 }

 /** Every press asks the closing search again, which turns its way out around; it stays open until that ends. */
 @Test fun aClosingLayerTakesEveryPress(){
  val nav=TvNav();var presses=0
  nav.searchOpen=true;nav.search.back={presses++;true}
  assertTrue(nav.goBack());assertTrue(nav.goBack());assertEquals(2,presses);assertTrue(nav.searchOpen)
 }

 @Test fun shortcutsCloseFirstOverTheNotifications(){
  val nav=TvNav();nav.noticesOpen=true;nav.notices.back={nav.noticesOpen=false;true};nav.shortcutsOpen=true
  assertTrue(nav.goBack());assertFalse(nav.shortcutsOpen);assertTrue(nav.noticesOpen)
  assertTrue(nav.goBack());assertFalse(nav.noticesOpen);assertFalse(nav.overlayOpen)
 }

 @Test fun aPagesStepKeepsNoFocusAndAPanelDoes(){
  val nav=TvNav();nav.layers.set(layer("page"),true)
  assertFalse(nav.overlayOpen)
  nav.searchOpen=true;assertTrue(nav.overlayOpen);assertFalse(nav.panelOpen);nav.searchOpen=false
  nav.layers.set(layer("panel",over=true),true);assertTrue(nav.overlayOpen);assertTrue(nav.panelOpen)
 }

 @Test fun aPageThatIsHiddenPassesBackOnAndAnswersAgainOnceShown(){
  val nav=TvNav();var hidden=true
  nav.layers.set(layer("under"),true);nav.layers.set(pageLayer(false,{hidden}){asked+="page";true},true)
  nav.goBack();assertEquals(listOf("under"),asked)
  hidden=false;nav.goBack();assertEquals(listOf("under","page"),asked)
 }
}
