# Edge01 pilot. Review /import file-name=inventory.rsc verbose=yes dry-run first.
# Existing EDGE01_DATA mount list and LAN bridge. No IP, firewall or USB changes.
# Not transactional. Use inventory-rollback.rsc after a partial installation.
{
    :local invTag "TuyaServer-Edge01-Inventory-v1"
    :local invID [/container/find where name="tuya-edge01" and interface="veth-edge01"]
    :if ([:len $invID] != 1) do={ :error "Expected tuya-edge01 and veth-edge01" }
    :if ([:tostr [/container/get $invID mountlists]] != "EDGE01_DATA") do={ :error "Check Edge mount lists" }
    :if ([:len [/container/find where mountlists~"EDGE01_DATA"]] != 1) do={ :error "Shared Edge mount list" }
    :if ([:len [/interface/bridge/find where name="bridge" and running]] != 1) do={ :error "LAN bridge missing" }
    :if ([:len [/disk/find where slot="edge01ram"]] + [:len [/file/find where name="edge01ram"]] > 0) do={ :error "RAM path exists" }
    :if ([:len [/container/mounts/find where src="edge01ram" or dst="/inventory"]] > 0) do={ :error "Inventory mount exists" }
    :if ([:len [/system/script/find where name="edge01-inventory"]] + [:len [/system/scheduler/find where name="edge01-inventory"]] > 0) do={ :error "Inventory task exists" }
    :if ([/system/resource/get free-memory] < 33554432) do={ :error "Not enough free memory" }
    /disk/add type=tmpfs slot=edge01ram tmpfs-max-size=1M smb-sharing=no media-sharing=no comment=$invTag
    :delay 2s
    /system/script/add name=edge01-inventory comment=$invTag policy=read,write,ftp source={
        :local invDisk [/disk/find where slot="edge01ram" and type="tmpfs" and mounted and mount-point="edge01ram" and comment="TuyaServer-Edge01-Inventory-v1"]
        :if ([:len $invDisk] != 1) do={ :error "Edge RAM not mounted" }
        :if (([/disk/get $invDisk smb-sharing] = true) || ([/disk/get $invDisk media-sharing] = true)) do={ :error "Edge RAM shared" }
        :local invFile "edge01ram/devices.json"
        :local invSeen [:toarray ""]
        :local invRows "["
        :local invCount 0
        :foreach invSrv in=[/ip/dhcp-server/find where interface="bridge" and !disabled] do={
            :local invServerName [/ip/dhcp-server/get $invSrv name]
            :foreach invLease in=[/ip/dhcp-server/lease/print as-value proplist=active-address,active-mac-address,host-name where status="bound" and active-server=$invServerName] do={
                :local invIP [:tostr ($invLease->"active-address")]
                :local invMAC [:tostr ($invLease->"active-mac-address")]
                :local invName [:tostr ($invLease->"host-name")]
                :if (!($invName~"^[A-Za-z0-9._-]+\$") || ([:len $invName] > 63)) do={ :set invName "" }
                :if (($invCount < 128) && ($invMAC~"^[0-9A-Fa-f][02468AaCcEe]:") && ($invMAC != "00:00:00:00:00:00") && (([:toip $invIP] in 10.0.0.0/8) || ([:toip $invIP] in 172.16.0.0/12) || ([:toip $invIP] in 192.168.0.0/16)) && (($invSeen->$invMAC) != true)) do={
                    :if ($invCount > 0) do={ :set invRows ($invRows . ",") }
                    :set invRows ($invRows . [:serialize to=json options=json.no-string-conversion value={"mac"=$invMAC;"ip"=$invIP;"name"=$invName;"protocol"="dhcp"}])
                    :set ($invSeen->$invMAC) true
                    :set invCount ($invCount + 1)
                }
            }
        }
        :foreach invArp in=[/ip/arp/print as-value proplist=address,mac-address where interface="bridge" and complete and !disabled] do={
            :local invIP [:tostr ($invArp->"address")]
            :local invMAC [:tostr ($invArp->"mac-address")]
            :if (($invCount < 128) && ($invMAC~"^[0-9A-Fa-f][02468AaCcEe]:") && ($invMAC != "00:00:00:00:00:00") && (([:toip $invIP] in 10.0.0.0/8) || ([:toip $invIP] in 172.16.0.0/12) || ([:toip $invIP] in 192.168.0.0/16)) && (($invSeen->$invMAC) != true)) do={
                :if ($invCount > 0) do={ :set invRows ($invRows . ",") }
                :set invRows ($invRows . [:serialize to=json options=json.no-string-conversion value={"mac"=$invMAC;"ip"=$invIP;"name"="";"protocol"="arp"}])
                :set ($invSeen->$invMAC) true
                :set invCount ($invCount + 1)
            }
        }
        :set invRows ($invRows . "]")
        :if ([:len [/file/find where name=$invFile]] = 0) do={
            /file/add name=$invFile type=file contents=$invRows
        } else={
            /file/set [/file/find where name=$invFile] contents=$invRows
        }
    }
    /system/script/run edge01-inventory use-script-permissions
    :if ([:len [/file/find where name="edge01ram/devices.json"]] != 1) do={ :error "Missing inventory snapshot" }
    /system/scheduler/add name=edge01-inventory comment=$invTag interval=1m start-time=startup on-event=edge01-inventory policy=read,write,ftp
    :local invRunning [/container/get $invID running]
    :if ($invRunning) do={ /container/stop $invID }
    :local invWait 0
    :while (([/container/get $invID stopped] != true) && ($invWait < 30)) do={ :delay 1s; :set invWait ($invWait + 1) }
    :if ([/container/get $invID stopped] != true) do={ :error "Edge did not stop" }
    :onerror invErr in={
        /container/mounts/add list=EDGE01_DATA src=edge01ram dst=/inventory mode=ro comment=$invTag
    } do={
        :if ($invRunning) do={ /container/start $invID }
        :error "Cannot add read-only mount, use inventory-rollback.rsc"
    }
    :if ($invRunning) do={ /container/start $invID }
    :put "Inventory mounted. Check Edge and scheduler run-count after one minute."
}
