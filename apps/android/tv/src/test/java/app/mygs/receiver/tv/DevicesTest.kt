package app.mygs.receiver.tv

import org.junit.Assert.*
import org.junit.Test

class DevicesTest {
 @Test fun member_page_has_remove_and_no_rename(){
  for(host in listOf(true,false))for(online in listOf(true,false)){
   val actions=memberActions(host,online,canWake=true)
   assertEquals("Remove from group",actions.last())
   assertTrue(actions.none{it.contains("Rename")})
  }
  assertEquals("Wake",memberActions(host=true,online=false,canWake=true).first())
 }
 @Test fun rawModelIdsReadAsThisTv(){
  assertEquals("This TV",friendlyDeviceName("sdk_google_atv64_amati_x86_64"))
  assertEquals("This TV",friendlyDeviceName(null))
  assertEquals("This TV",friendlyDeviceName("  "))
  assertEquals("Living Room TV",friendlyDeviceName("Living Room TV"))
  assertEquals("SHIELD",friendlyDeviceName("SHIELD"))
  assertEquals("bravia",friendlyDeviceName("bravia"))
 }
}
