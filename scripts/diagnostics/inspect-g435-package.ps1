# PowerShell 7. Reads resource bytes only, without loading the updater as an assembly.
$ErrorActionPreference = 'Stop'
$file = Join-Path $PSScriptRoot '../../.tools/G435Update_3.1.1.14.exe'
if ((Get-FileHash $file).Hash -ne '73A3A8FE71F043DBCEF245FCD92D7B17BCA2FF68222AE17E3B353018DC0C701A') {
    throw 'Expected the inspected Logitech 3.1.1.14 package'
}
$pe = [System.Reflection.PortableExecutable.PEReader]::new([IO.File]::OpenRead($file))
$images = @{}
try {
    $md = [System.Reflection.Metadata.PEReaderExtensions]::GetMetadataReader($pe)
    $section = $pe.GetSectionData($pe.PEHeaders.CorHeader.ResourcesDirectory.RelativeVirtualAddress)
    foreach ($handle in $md.ManifestResources) {
        $resource = $md.GetManifestResource($handle)
        if ($md.GetString($resource.Name) -notlike '*.Files.resources') { continue }
        $reader = $section.GetReader()
        $reader.Offset = $resource.Offset
        $length = $reader.ReadInt32()
        $resources = [Resources.ResourceReader]::new([IO.MemoryStream]::new($reader.ReadBytes($length), $false))
        try {
            foreach ($variant in 'Realtek','Midgar','Holtek') {
                $type = ''
                $raw = $null
                $resources.GetResourceData("Fw${variant}DgPayload", [ref]$type, [ref]$raw)
                if ($type -ne 'ResourceTypeCode.ByteArray' -or [BitConverter]::ToInt32($raw,0) -ne $raw.Length-4) {
                    throw "Unexpected payload format for $variant"
                }
                # Latin1 keeps one character per byte, including zeros.
                $images[$variant] = [Text.Encoding]::Latin1.GetString($raw,4,$raw.Length-4)
            }
        } finally { $resources.Dispose() }
    }
} finally { $pe.Dispose() }
if ($images.Count -ne 3) { throw 'Missing receiver images' }
foreach ($key in $images.Keys) {
    $image = $images[$key]
    "$key bytes=$($image.Length)"
    foreach ($pattern in 'BATT_LOW','BATT_SHUTDOWN','battchg','CHG ERR: NO BATTERY','DONGLE_LGT') {
        "$pattern offset=$($image.IndexOf($pattern,[StringComparison]::Ordinal))"
    }
    foreach ($hex in '06C4FF8534','0902F7000401048032','6D04CB0A','0F240804DA0B') {
        $needle = [Text.Encoding]::Latin1.GetString([Convert]::FromHexString($hex))
        "$hex offset=$($image.IndexOf($needle,[StringComparison]::Ordinal))"
    }
}
$a = $images.Realtek
$b = $images.Midgar
if ($a.Length -ne $b.Length) { throw 'Different image sizes' }
$differences = 0
for ($i=0; $i -lt $a.Length; $i++) {
    if ($a[$i] -cne $b[$i]) { $differences++ }
}
"Realtek/Midgar different bytes=$differences"
