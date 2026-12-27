package app.mygs.phone.library

import app.mygs.core.hosts.PairedHost
import app.mygs.core.library.Filters
import app.mygs.core.library.Game
import app.mygs.core.library.HostStatus
import app.mygs.core.library.HostView
import app.mygs.core.library.LibraryModel
import app.mygs.core.library.libraryFilters
import org.junit.After
import org.junit.Assert.*
import org.junit.Test

class LibraryTilesTest {
 private fun game(host:String,name:String,source:String="steam")=Game(host,name,name,name,true,true,false,source,false)
 private fun view(id:String,vararg games:Game)=HostView(PairedHost(id,id,"10.0.0.1:1",byteArrayOf()),HostStatus.ONLINE,games.toList())
 private val model=LibraryModel({emptyList()},{it()},{it()})
 private val tiles=LibraryTiles(model)
 @After fun end(){libraryFilters=Filters();model.close()}
 private fun names(query:String="")=tiles.shown(query).map{it.game.name}

 @Test fun the_tiles_are_sorted_again_only_when_something_changed(){
  model.preview(listOf(view("a",game("a","Hades"),game("a","Celeste"))))
  val first=tiles.shown("")
  assertEquals(listOf("Celeste","Hades"),first.map{it.game.name})
  assertSame("a page opened again",first,tiles.shown(""))
  // A host that answers the same leaves the list as it is; a new game keeps the tiles beside it.
  model.preview(listOf(view("a",game("a","Hades"),game("a","Celeste"))))
  assertSame(first,tiles.shown(""))
  model.preview(listOf(view("a",game("a","Hades"),game("a","Celeste"),game("a","Braid"))))
  assertEquals(listOf("Braid","Celeste","Hades"),names());assertSame(first[0],tiles.shown("")[1])
  assertEquals(listOf("Hades"),names("had"));assertEquals(3,names().size)
  libraryFilters=Filters(favorites=true);assertTrue(names().isEmpty())
 }
 @Test fun a_host_picked_earlier_narrows_only_while_there_are_two(){
  libraryFilters=Filters(host="a")
  model.preview(listOf(view("a",game("a","Hades")),view("b",game("b","Celeste"))))
  assertEquals(listOf("Hades"),names());assertEquals("a",tiles.filters().host)
  model.preview(listOf(view("b",game("b","Celeste"))))
  assertEquals(listOf("Celeste"),names());assertEquals("",tiles.filters().host)
 }
 @Test fun a_page_starts_at_the_first_cover_in_sight(){
  model.preview(listOf(view("a",*Array(40){game("a","Game %02d".format(it))})))
  assertEquals("Game 00",tiles.page("").first().name);assertEquals(18,tiles.page("").size)
  assertEquals("Game 30",tiles.page("",30).first().name);assertEquals(10,tiles.page("",30).size)
 }
}
