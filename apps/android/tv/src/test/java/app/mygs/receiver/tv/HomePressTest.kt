package app.mygs.receiver.tv

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Test

class HomePressTest {
 @Test fun home_closes_the_search_the_cards_and_an_open_menu_through_its_own_close(){
  val nav=TvNav();var closed=0
  nav.searchOpen=true;nav.noticesOpen=true
  nav.layer={};nav.layers.set(Layer(over=true){closed++;true},true)
  closeOverlays(nav)
  assertFalse(nav.searchOpen);assertFalse(nav.noticesOpen);assertEquals(1,closed)
 }

 @Test fun home_leaves_a_screen_back_hook_alone_when_no_menu_is_open(){
  val nav=TvNav();var screen=0
  nav.layers.set(Layer(over=false){screen++;true},true)
  closeOverlays(nav)
  assertEquals(0,screen)
 }
}
