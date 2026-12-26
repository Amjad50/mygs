package app.mygs.core.library

import app.mygs.core.hosts.PairedHost
import app.mygs.core.join.Roster
import app.mygs.receiver.FeatureResponse
import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Test
import java.util.concurrent.LinkedBlockingQueue
import java.util.concurrent.TimeUnit

class PlayingTest {
 private val host=PairedHost("h","Den","127.0.0.1:1",byteArrayOf(1))
 private fun reply(request:String,body:String)=JSONObject(request).getLong("request_id").let{id->
  FeatureResponse.decode("""{"request_id":$id,"status":200,"length":${body.length},"content_type":"application/json","etag":null}
$body""".toByteArray(),id)
 }

 @Test fun a_roster_is_the_hosts_last_answer_and_goes_with_it(){
  var body:String?="""{"state":"running","instance":"i","roster":3}"""
  val posted=LinkedBlockingQueue<()->Unit>()
  val model=LibraryModel({listOf(host)},{},{it()},call={_,request->body?.let{reply(request,it)}})
  model.preview(listOf(HostView(host,HostStatus.ONLINE,emptyList())))
  val rosters=Rosters(model){posted.put(it)}
  fun poll(){rosters.poll("h");posted.poll(3,TimeUnit.SECONDS)!!.invoke()}
  poll();assertEquals(mapOf("h" to Roster(true,"i",revision=3)),rosters.all)
  // No answer: nothing is known to run there.
  body=null;poll();assertEquals(emptyMap<String,Roster>(),rosters.all)
  model.close()
 }

 @Test fun a_swap_or_close_that_cannot_be_asked_says_why(){
  val model=LibraryModel({listOf(host)},{},{it()})
  model.preview(listOf(HostView(host,HostStatus.ONLINE,emptyList())))
  val rosters=Rosters(model){it()};val said=mutableListOf<String?>()
  rosters.swap("h",1,2){said+=it};rosters.swap("gone",1,2){said+=it};rosters.close("gone"){said+=it}
  assertEquals(listOf<String?>("The game is no longer running","The host is no longer paired","The host is no longer paired"),said)
  model.close()
 }
}
