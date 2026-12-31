$ErrorActionPreference = 'Stop'
$devices = @(Get-PnpDevice -PresentOnly | Where-Object InstanceId -like 'USB\VID_046D&PID_0ACB\*')
if ($devices.Count -ne 1) { throw 'Expected one G435 0ACB' }
$id = $devices[0].InstanceId
$parentId = (Get-PnpDeviceProperty -InstanceId $id -KeyName DEVPKEY_Device_Parent).Data
$port = (Get-PnpDeviceProperty -InstanceId $id -KeyName DEVPKEY_Device_Address).Data
if (-not ('G435Descriptors' -as [type])) {
Add-Type -TypeDefinition @'
using System;
using System.ComponentModel;
using System.Runtime.InteropServices;
using Microsoft.Win32.SafeHandles;
public static class G435Descriptors {
    [DllImport("cfgmgr32.dll",CharSet=CharSet.Unicode)]
    static extern int CM_Get_Device_Interface_ListW(ref Guid guid,string id,[Out] char[] paths,int n,int flags);
    [DllImport("kernel32.dll", CharSet=CharSet.Unicode,SetLastError=true)]
    static extern SafeFileHandle CreateFileW(string path,uint access,int share,IntPtr security,int mode,int flags,IntPtr template);
    [DllImport("kernel32.dll",SetLastError=true)]
    static extern bool DeviceIoControl(SafeFileHandle h,uint code,byte[] input,int n,[Out] byte[] output,int size,out int returned,IntPtr asyncPtr);
    static byte[] Read(SafeFileHandle hub,int port,byte kind,int length) {
        byte[] request=new byte[12+length], response=new byte[12+length];
        BitConverter.GetBytes(port).CopyTo(request,0);
        request[4]=128; request[5]=6; request[7]=kind;
        BitConverter.GetBytes((ushort)length).CopyTo(request,10);
        int n;
        // IOCTL_USB_GET_DESCRIPTOR_FROM_NODE_CONNECTION only
        if(!DeviceIoControl(hub,0x220410,request,request.Length,response,response.Length,out n,IntPtr.Zero))
            throw new Win32Exception(Marshal.GetLastWin32Error());
        if(n!=response.Length || response[13]!=kind) throw new Exception("Incomplete USB descriptor");
        byte[] desc=new byte[length];
        Array.Copy(response,12,desc,0,length);
        return desc;
    }
    public static byte[] Config(string parent,int port) {
        Guid g=new Guid("F18A0E88-C30C-11D0-8815-00A0C906BED8");
        char[] paths=new char[4096];
        if(CM_Get_Device_Interface_ListW(ref g,parent,paths,paths.Length,0)!=0 || paths[0]==0) throw new Exception("Missing hub");
        using(var h=CreateFileW(new string(paths).Split('\0')[0],0,3,IntPtr.Zero,3,0,IntPtr.Zero)) {
            if(h.IsInvalid) throw new Win32Exception(Marshal.GetLastWin32Error());
            byte[] d=Read(h,port,1,18);
            if(BitConverter.ToUInt16(d,8)!=0x046d || BitConverter.ToUInt16(d,10)!=0x0acb) throw new Exception("Wrong device");
            return Read(h,port,2,BitConverter.ToUInt16(Read(h,port,2,9),2));
        }
    }
}
'@
}
$config = [G435Descriptors]::Config($parentId,$port)
for ($i=0; $i -lt $config.Length; $i+=$len) {
    $len = $config[$i]
    if ($len -lt 2 -or $i+$len -gt $config.Length) { throw 'Invalid descriptor length' }
    [BitConverter]::ToString($config,$i,$len)
}
