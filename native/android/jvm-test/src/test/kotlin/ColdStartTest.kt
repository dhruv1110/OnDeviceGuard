import io.github.dhruv1110.ondeviceguard.*
import com.sun.jna.Structure
import com.sun.jna.Pointer
import kotlinx.coroutines.runBlocking
import java.util.concurrent.CountDownLatch
import java.util.concurrent.Executors
import java.util.concurrent.TimeUnit
import kotlin.test.*

class ColdStartTest {
    @Test fun concurrentFirstUseAndRegisteredStructLayouts() {
        val start=CountDownLatch(1);val pool=Executors.newFixedThreadPool(16)
        try {
            val futures=(0 until 32).map { pool.submit {
                start.await()
                runBlocking {
                    val e=GuardEngine(null);val p=e.validatePolicy(defaultPolicy());val s=e.captureUtf16("4111111111111111".map{it.code.toUShort()})
                    val j=e.startText(s,p);val result=j.result();assertEquals(Status.COMPLETE,result.status);assertEquals(Action.REDACT,result.action)
                    j.release();s.release();e.shutdown();j.destroy();s.destroy();p.destroy();e.destroy()
                }
            } }
            start.countDown();futures.forEach{it.get(30,TimeUnit.SECONDS)}
        } finally {pool.shutdownNow()}
        // Direct mapping creates CIFs inside JVM-serialized object initialization.
        // Verify their descriptors are already initialized, without warming them here.
        val method=Structure::class.java.getDeclaredMethod("getTypeInfo");method.isAccessible=true
        val structures=UniffiLib::class.java.declaredMethods.flatMap{it.parameterTypes.toList()+it.returnType}.filter{Structure.ByValue::class.java.isAssignableFrom(it)}.distinct()
        assertTrue(structures.isNotEmpty())
        for(type in structures) {
            val instance=Structure.newInstance(type.asSubclass(Structure::class.java));val descriptor=method.invoke(instance) as Pointer
            assertEquals(instance.size().toLong(),descriptor.getLong(0),type.simpleName)
        }
    }
}
