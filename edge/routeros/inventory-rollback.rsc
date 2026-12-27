# Remove only the optional inventory job, mount and its RAM disk.
{
    :local invTag "TuyaServer-Edge01-Inventory-v1"
    :local invID [/container/find where name="tuya-edge01" and interface="veth-edge01"]
    :local invMount [/container/mounts/find where list="EDGE01_DATA" and dst="/inventory" and comment=$invTag]
    :local invDisk [/disk/find where slot="edge01ram" and type="tmpfs" and comment=$invTag]
    :if ([:len $invMount] > 0) do={
        :if ([:len [/container/find where mountlists~"EDGE01_DATA"]] > 1) do={ :error "Check shared mount list" }
        :if ([:len [/container/find where mountlists~"EDGE01_DATA"]] != [:len $invID]) do={ :error "Check Edge identity" }
    }
    :foreach invTask in=[/system/scheduler/find where name="edge01-inventory" and comment=$invTag] do={ /system/scheduler/remove $invTask }
    :delay 1s
    :if ([:len [/system/script/job/find where script="edge01-inventory"]] > 0) do={ :error "Retry when job finishes" }
    :foreach invScript in=[/system/script/find where name="edge01-inventory" and comment=$invTag] do={ /system/script/remove $invScript }
    :if ([:len $invMount] > 0) do={
        :local invRunning false
        :if ([:len $invID] = 1) do={
            :set invRunning [/container/get $invID running]
            :if ($invRunning) do={ /container/stop $invID }
            :local invWait 0
            :while (([/container/get $invID stopped] != true) && ($invWait < 30)) do={ :delay 1s; :set invWait ($invWait + 1) }
            :if ([/container/get $invID stopped] != true) do={ :error "Edge did not stop" }
        }
        :onerror invErr in={ /container/mounts/remove $invMount } do={
            :if ($invRunning) do={ /container/start $invID }
            :error "Could not remove inventory mount"
        }
        :if ($invRunning) do={ /container/start $invID }
    }
    :if ([:len $invDisk] = 1) do={
        :if ([:len [/container/mounts/find where src~"edge01ram"]] > 0) do={ :error "RAM still in use" }
        :if ([:len [/file/find where name~"^edge01ram/" and name!="edge01ram/devices.json"]] > 0) do={ :error "Unexpected files on RAM disk" }
        /disk/remove $invDisk
    }
    :put "Inventory removed. Edge node data preserved."
}
