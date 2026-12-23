import org.junit.Test
import uniffi.yadori_ffi.uniffiEnsureInitialized

class BridgeTest {
    @Test
    fun loadsHostLibraryAndChecksUniFfiContract() {
        uniffiEnsureInitialized()
    }
}
