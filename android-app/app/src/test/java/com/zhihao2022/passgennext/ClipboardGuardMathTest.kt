package com.zhihao2022.passgennext

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * JVM unit tests (JUnit4) for the pure-Kotlin [ClipboardGuardMath] helper
 * written by agent C. No Android APIs are touched here: this object must
 * stay free of android.* imports so it can run on the host JVM.
 *
 * Assumed signatures (from the integration contract):
 *   object ClipboardGuardMath {
 *       fun sha256Hex(data: ByteArray): String
 *       fun shouldClear(storedHash: String, currentText: String?): Boolean
 *   }
 *
 * NOTE (agent merger): if C's final signatures differ, adjust only this
 * file's call sites; the expected values below are standard SHA-256
 * digests and must not be changed to match a wrong implementation.
 */
class ClipboardGuardMathTest {

    // ---- sha256Hex: known-answer vectors (NIST / FIPS 180-4 examples) ----

    @Test
    fun sha256Hex_emptyInputMatchesStandardDigest() {
        assertEquals(
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855",
            ClipboardGuardMath.sha256Hex(ByteArray(0)).lowercase()
        )
    }

    @Test
    fun sha256Hex_abcMatchesStandardDigest() {
        assertEquals(
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
            ClipboardGuardMath.sha256Hex("abc".toByteArray(Charsets.UTF_8)).lowercase()
        )
    }

    @Test
    fun sha256Hex_longerNistVectorMatchesStandardDigest() {
        // 56-byte NIST example message.
        val msg = "abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"
        assertEquals(
            "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1",
            ClipboardGuardMath.sha256Hex(msg.toByteArray(Charsets.UTF_8)).lowercase()
        )
    }

    @Test
    fun sha256Hex_is64HexDigitsAndDeterministic() {
        val input = "passgen-test-input".toByteArray(Charsets.UTF_8)
        val first = ClipboardGuardMath.sha256Hex(input)
        val second = ClipboardGuardMath.sha256Hex(input.copyOf())
        assertEquals(first, second)
        val normalized = first.lowercase()
        assertEquals(64, normalized.length)
        assertTrue(normalized.all { it in '0'..'9' || it in 'a'..'f' })
    }

    @Test
    fun sha256Hex_differentInputsGiveDifferentDigests() {
        val a = ClipboardGuardMath.sha256Hex("abc".toByteArray(Charsets.UTF_8))
        val b = ClipboardGuardMath.sha256Hex("abd".toByteArray(Charsets.UTF_8))
        assertFalse(a.equals(b, ignoreCase = true))
    }

    // ---- shouldClear ----

    // Standard SHA-256 of "abc", used as the stored hash so these tests
    // do not merely round-trip through the code under test.
    private val hashOfAbc =
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    private val hashOfEmpty =
        "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"

    @Test
    fun shouldClear_identicalTextIsTrue() {
        assertTrue(ClipboardGuardMath.shouldClear(hashOfAbc, "abc"))
    }

    @Test
    fun shouldClear_emptyTextWithItsHashIsTrue() {
        assertTrue(ClipboardGuardMath.shouldClear(hashOfEmpty, ""))
    }

    @Test
    fun shouldClear_nullCurrentTextIsFalse() {
        assertFalse(ClipboardGuardMath.shouldClear(hashOfAbc, null))
        assertFalse(ClipboardGuardMath.shouldClear(hashOfEmpty, null))
    }

    @Test
    fun shouldClear_differentTextIsFalse() {
        assertFalse(ClipboardGuardMath.shouldClear(hashOfAbc, "abd"))
        assertFalse(ClipboardGuardMath.shouldClear(hashOfAbc, "abc "))
        assertFalse(ClipboardGuardMath.shouldClear(hashOfAbc, " abc"))
        assertFalse(ClipboardGuardMath.shouldClear(hashOfAbc, ""))
        // Right text, wrong stored hash (hash of the empty string).
        assertFalse(ClipboardGuardMath.shouldClear(hashOfEmpty, "abc"))
    }

    @Test
    fun shouldClear_isCaseSensitive() {
        assertFalse(ClipboardGuardMath.shouldClear(hashOfAbc, "ABC"))
        assertFalse(ClipboardGuardMath.shouldClear(hashOfAbc, "Abc"))
        assertFalse(ClipboardGuardMath.shouldClear(hashOfAbc, "aBc"))
    }

    @Test
    fun shouldClear_roundTripThroughSha256Hex() {
        // Consistency check only; the known-answer tests above pin the
        // digest itself to the standard, so this cannot mask a broken hash.
        val text = "TEST-ONLY-123"
        val stored = ClipboardGuardMath.sha256Hex(text.toByteArray(Charsets.UTF_8))
        assertTrue(ClipboardGuardMath.shouldClear(stored, text))
        assertFalse(ClipboardGuardMath.shouldClear(stored, "TEST-ONLY-124"))
        assertFalse(ClipboardGuardMath.shouldClear(stored, null))
    }
}
