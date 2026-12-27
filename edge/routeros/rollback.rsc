# Remove only tagged pilot resources. Retain credentials and data for manual handling.
{
    :local ownerTag "TuyaServer-Edge01-v011"
    :local edgeID [/container/find where name="tuya-edge01" and comment=$ownerTag]
    :if ([:len $edgeID] = 1) do={
        /container/set $edgeID start-on-boot=no
        :if ([/container/get $edgeID running] = true) do={ /container/stop $edgeID }
        :local ticks 0
        :while (([/container/get $edgeID stopped] != true) && ($ticks < 60)) do={ :delay 1s; :set ticks ($ticks + 1) }
        :if ([/container/get $edgeID stopped] != true) do={ :error "Inspect container status first. Isolation kept." }
        /container/remove $edgeID
        :delay 3s
    }
    :if ([:len [/container/find where name="tuya-edge01" or interface="veth-edge01"]] > 0) do={ :error "Container still present. Isolation kept." }
    :foreach item in=[/container/mounts/find where list="EDGE01_DATA" and comment=$ownerTag] do={ /container/mounts/remove $item }
    :foreach item in=[/interface/bridge/port/find where bridge="br-edge01" and interface="veth-edge01" and comment=$ownerTag] do={ /interface/bridge/port/remove $item }
    :if ([:len [/interface/bridge/port/find where bridge="br-edge01"]] > 0) do={ :error "Extra bridge ports. Isolation kept." }
    :foreach item in=[/interface/veth/find where name="veth-edge01" and comment=$ownerTag] do={ /interface/veth/remove $item }
    :foreach item in=[/ip/address/find where interface="br-edge01" and comment=$ownerTag] do={ /ip/address/remove $item }
    :foreach item in=[/ip/firewall/nat/find where comment=$ownerTag] do={ /ip/firewall/nat/remove $item }
    :foreach item in=[/ip/firewall/filter/find where comment=$ownerTag] do={ /ip/firewall/filter/remove $item }
    :foreach item in=[/ipv6/firewall/filter/find where comment=$ownerTag] do={ /ipv6/firewall/filter/remove $item }
    :foreach item in=[/interface/bridge/find where name="br-edge01" and comment=$ownerTag] do={ /interface/bridge/remove $item }
    :put "Review retained edge01-data, archive and root directory. Revoke the node on Hub if retired."
}
