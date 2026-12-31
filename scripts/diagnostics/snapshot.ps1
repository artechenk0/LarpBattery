$ErrorActionPreference = 'Stop'
Get-Date -Format o
$devices = Get-PnpDevice -PresentOnly | Where-Object {
    $_.InstanceId -match '^(USB|HID)\\VID_(3151&PID_402D|046D&PID_0ACB)' -or
    $_.FriendlyName -match 'G435'
}
foreach ($device in $devices) {
    $properties = Get-PnpDeviceProperty -InstanceId $device.InstanceId
    $battery = $properties | Where-Object {
        $_.KeyName -match 'Battery|Charging|104EA319-6EE2-4701-BD47-8DDBF425BBE5.* [27]$|Bluetooth_LastConnectedTime'
    }
    [pscustomobject]@{
        Name = $device.FriendlyName
        Interface = ($device.InstanceId -split '\\')[0..1] -join '\'
        PnpStatus = $device.Status
        BatteryProperties = ($battery | ForEach-Object { "$($_.KeyName)=$($_.Data)" }) -join ', '
    }
}
