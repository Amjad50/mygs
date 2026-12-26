package app.mygs.core.asks

import app.mygs.core.panel.PanelReply
import org.junit.Assert.*
import org.junit.Test

class OwnNoticeTest {
 private fun own(version:String)=HostNotice("","MyGS","update:$version","MyGS $version is available","",5,false,"info",NoticeOpens.UPDATE)

 @Test fun theAppsOwnNoticeIsListedAndItsDismissalAsksNoHost(){
  val asked=mutableListOf<String>()
  val notices=HostNotices({_,m,p,_,_->asked+="$m $p";null},{emptyList()},{it()},{it()})
  notices.say(own("0.60.0"));notices.say(own("0.61.0"))
  assertEquals("one at a time",listOf("update:0.61.0"),notices.items.map{it.id})
  notices.refresh();assertEquals("no host takes it away",1,notices.items.size)
  notices.dismiss(notices.items.single());assertTrue(notices.items.isEmpty())
  notices.say(own("0.60.0"));notices.clear();assertTrue(notices.items.isEmpty())
  notices.say(own("0.60.0"));notices.say(null);assertTrue(notices.items.isEmpty())
  assertEquals(emptyList<String>(),asked)
 }

 @Test fun aDismissalItsHostDidNotTakeIsListedAgain(){
  val list="""{"items":[{"id":"n1","kind":"event","severity":"info","title":"Download finished","created":1}]}"""
  fun listed(status:Int?):Pair<Int,Boolean>{
   val library=ArrayDeque<()->Unit>();val sends=ArrayDeque<()->Unit>();var kept=false
   val notices=HostNotices({_,m,_,_,_->if(m=="GET")PanelReply(200,list) else status?.let{PanelReply(it,"")}},{listOf("den" to "Den")},{library.addLast(it)},{it()},{sends.addLast(it)})
   notices.refresh();library.removeFirst()()
   notices.dismiss(notices.items.single()){kept=true}
   assertTrue("gone at once",notices.items.isEmpty())
   assertTrue("the library's threads stay free",library.isEmpty())
   sends.removeFirst()()
   return notices.items.size to kept
  }
  for(status in listOf(null,500,403))assertEquals("$status",1 to true,listed(status))
  for(status in listOf(204,404))assertEquals("$status: taken, or no longer there",0 to false,listed(status))
 }
}
