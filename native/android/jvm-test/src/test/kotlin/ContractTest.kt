import io.github.dhruv1110.ondeviceguard.*
import kotlinx.coroutines.runBlocking
import kotlin.test.*
class ContractTest {
    @Test fun textPreflight() = runBlocking {
        val e=GuardEngine(null)
        assertFailsWith<GuardException.InputTooLarge>{e.captureText("€".repeat(100000))}
        assertFailsWith<GuardException.InvalidEncoding>{e.captureText("\ud800")}
        val s=e.captureText("😀 4111111111111111");s.release();s.destroy();e.shutdown();e.destroy()
    }

    @Test fun sharedCorpus() = runBlocking {
        val corpus=org.json.JSONObject(java.io.File(System.getProperty("guard.corpus")).readText()).getJSONArray("cases")
        val e=GuardEngine(null);val p=e.validatePolicy(defaultPolicy())
        fun name(n:String)=n.lowercase().split("_").mapIndexed { i,v -> if(i==0)v else v.replaceFirstChar{it.uppercase()} }.joinToString("")
        for(i in 0 until corpus.length()) {
            val c=corpus.getJSONObject(i);val s=e.captureUtf16(c.getString("text").map{it.code.toUShort()});val j=e.startText(s,p);val r=j.result()
            assertEquals(c.getString("status"),name(r.status.name),c.getString("id"));assertEquals(c.getString("action"),name(r.action.name),c.getString("id"))
            val expected=c.getJSONArray("detectors");assertEquals((0 until expected.length()).map{expected.getString(it)}.sorted(),r.findings.map{name(it.detector.name)}.sorted(),c.getString("id"))
            if(!c.isNull("redacted"))assertEquals(c.getString("redacted"),j.readRedactedText(),c.getString("id")) else assertFails{j.readRedactedText()}
            j.release();s.release();j.destroy();s.destroy()
        };e.shutdown();p.destroy();e.destroy()
    }

    @Test fun sharedCoreAndLifetime() = runBlocking {
        val e = GuardEngine(null)
        val s = e.captureUtf16("😀 4111111111111111".map { it.code.toUShort() })
        val p = e.validatePolicy(defaultPolicy()); val j = e.startText(s,p)
        val r = j.result(); assertEquals(Status.COMPLETE,r.status); assertEquals(Action.REDACT,r.action)
        assertEquals(5u,r.findings.first().startUtf8); assertEquals(3u,r.findings.first().startUtf16)
        assertEquals("😀 [REDACTED_PAYMENT_CARD]",j.readRedactedText()); assertEquals(r.evaluationId,j.result().evaluationId)
        s.release();j.release();e.shutdown(); assertFails { j.readRedactedText() }
        s.destroy();j.destroy();p.destroy();e.destroy()
    }
    @Test fun malformedEncoding() = runBlocking { val e=GuardEngine(null);assertFails { e.captureUtf16(listOf(0xd800u.toUShort())) }; e.shutdown();e.destroy() }
}
