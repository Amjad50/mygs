package app.mygs.phone.library

import app.mygs.core.library.Filters
import app.mygs.core.library.Game
import app.mygs.core.library.LibraryModel
import app.mygs.core.library.Shown
import app.mygs.core.library.inEffect
import app.mygs.core.library.keepSame
import app.mygs.core.library.libraryFilters
import app.mygs.core.library.search
import app.mygs.core.library.shelf

/** The covers a page may show, for [LibraryTiles.page]. */
private const val PAGE_COVERS=18

/** The Library's tiles, sorted once for each change and kept while a game page, another tab or a stream is open. UI thread, but for the first at a start. */
class LibraryTiles(private val model:LibraryModel){
 private var from:List<Any?>?=null
 private var last=emptyList<Shown>()
 /** The filters as they narrow the tiles now: with one host paired the Host row is gone, so a host picked earlier no longer does. */
 fun filters():Filters=libraryFilters.inEffect(model.titles){model.views.size>1&&model.host(it)!=null}
 /** Those the filters and the search [query] let through. A poll that changes nothing leaves what they are made from as it was, and a tile that did not change stays the same one. */
 fun shown(query:String):List<Shown> {
  val titles=model.titles;val filters=filters();val playFirst=model.playFirst
  val now=listOf(titles,filters,model.views,query,playFirst)
  if(now==from)return last
  android.os.Trace.beginSection("MygsLibrary.shelf")
  try{last=keepSame(shelf(search(titles,query),filters,{!model.offline(it)},model::jobs,{model.host(it)?.name},playFirst,model::online),last)}
  finally{android.os.Trace.endSection()}
  from=now
  return last
 }
 /** The games of the page from tile [first] on: [app.mygs.phone.PhoneActivity] decodes their covers before the tiles are composed. */
 fun page(query:String,first:Int=0):List<Game> =shown(query).drop(first).take(PAGE_COVERS).map{it.game}
}
