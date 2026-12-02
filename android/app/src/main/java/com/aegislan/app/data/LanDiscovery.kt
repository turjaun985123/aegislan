package com.aegislan.app.data

import android.content.Context
import android.net.wifi.WifiManager
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.withContext
import org.json.JSONObject
import java.net.DatagramPacket
import java.net.DatagramSocket
import java.net.InetAddress
import java.net.InetSocketAddress
import java.net.NetworkInterface
import java.net.SocketTimeoutException
import java.util.Collections

/**
 * Finds AegisLAN servers by broadcasting the public discovery magic on UDP
 * port 53539. Replies are small JSON documents containing the server URL.
 */
class LanDiscovery(private val context: Context) {

    suspend fun discover(timeoutMs: Long = 2200L): List<DiscoveredServer> = withContext(Dispatchers.IO) {
        val found = linkedMapOf<String, DiscoveredServer>()
        val lock = runCatching {
            val wifi = context.applicationContext.getSystemService(Context.WIFI_SERVICE) as? WifiManager
            wifi?.createMulticastLock("aegislan-discovery")?.apply {
                setReferenceCounted(false)
                acquire()
            }
        }.getOrNull()

        val socket = DatagramSocket(null)
        try {
            socket.reuseAddress = true
            socket.broadcast = true
            socket.bind(InetSocketAddress(0))
            socket.soTimeout = 350

            val payload = MAGIC.toByteArray(Charsets.UTF_8)
            val targets = broadcastTargets()
            repeat(3) {
                for (target in targets) {
                    runCatching {
                        socket.send(DatagramPacket(payload, payload.size, target, DISCOVERY_PORT))
                    }
                }
                kotlinx.coroutines.delay(220)
            }

            val deadline = System.currentTimeMillis() + timeoutMs
            val buffer = ByteArray(2048)
            while (System.currentTimeMillis() < deadline) {
                ensureActive()
                val packet = DatagramPacket(buffer, buffer.size)
                try {
                    socket.receive(packet)
                } catch (_: SocketTimeoutException) {
                    continue
                }
                val text = String(packet.data, 0, packet.length, Charsets.UTF_8).trim()
                val json = runCatching { JSONObject(text) }.getOrNull() ?: continue
                if (json.optString("service") != "aegislan") continue
                val url = json.optString("url").trim().trimEnd('/')
                if (url.isBlank()) continue
                found[url] = DiscoveredServer(
                    url = url,
                    hostname = json.optString("hostname", "AegisLAN"),
                    root = json.optString("root", "Vault"),
                    mode = json.optString("mode", "balanced"),
                    requiresPin = json.optBoolean("requires_pin", true),
                )
            }
        } finally {
            runCatching { socket.close() }
            runCatching { lock?.release() }
        }
        found.values.toList()
    }

    private fun broadcastTargets(): List<InetAddress> {
        val targets = linkedSetOf<InetAddress>()
        runCatching { targets.add(InetAddress.getByName("255.255.255.255")) }
        runCatching {
            val interfaces = NetworkInterface.getNetworkInterfaces()
            for (network in Collections.list(interfaces)) {
                if (!network.isUp || network.isLoopback) continue
                for (address in network.interfaceAddresses) {
                    address.broadcast?.let { targets.add(it) }
                }
            }
        }
        return targets.toList()
    }

    private companion object {
        const val DISCOVERY_PORT = 53539
        const val MAGIC = "AEGISLAN_DISCOVER_V1"
    }
}
