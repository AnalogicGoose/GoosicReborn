import AppKit
import UniformTypeIdentifiers
let d=CommandLine.arguments[1], w=Int(CommandLine.arguments[2])!, out=CommandLine.arguments[3]
func img(_ n:String)->CGImage{let s=CGImageSourceCreateWithURL(URL(fileURLWithPath:d+"/"+n) as CFURL,nil)!;return CGImageSourceCreateImageAtIndex(s,0,nil)!}
let c=img("colour.png"),m=img("mask.png"),W=c.width,H=c.height
let sp=CGColorSpace(name:CGColorSpace.sRGB)!
func raw(_ i:CGImage)->[UInt8]{var b=[UInt8](repeating:0,count:W*H*4);let x=CGContext(data:&b,width:W,height:H,bitsPerComponent:8,bytesPerRow:W*4,space:sp,bitmapInfo:CGImageAlphaInfo.noneSkipLast.rawValue)!;x.draw(i,in:CGRect(x:0,y:0,width:W,height:H));return b}
var a=raw(c);let k=raw(m)
for i in stride(from:0,to:a.count,by:4){let q=Int(k[i]);for j in 0..<3{a[i+j]=UInt8(Int(a[i+j])*q/255)};a[i+3]=UInt8(q)}
let x=CGContext(data:&a,width:W,height:H,bitsPerComponent:8,bytesPerRow:W*4,space:sp,bitmapInfo:CGImageAlphaInfo.premultipliedLast.rawValue)!
let h=Int((Double(w)*Double(H)/Double(W)).rounded())
let y=CGContext(data:nil,width:w,height:h,bitsPerComponent:8,bytesPerRow:0,space:sp,bitmapInfo:CGImageAlphaInfo.premultipliedLast.rawValue)!
y.interpolationQuality = .high;y.draw(x.makeImage()!,in:CGRect(x:0,y:0,width:w,height:h))
for (t,e) in [(UTType.png,"png"),(UTType.heic,"heic")]{let q=CGImageDestinationCreateWithURL(URL(fileURLWithPath:out+"."+e) as CFURL,t.identifier as CFString,1,nil)!;CGImageDestinationAddImage(q,y.makeImage()!,[kCGImageDestinationLossyCompressionQuality:0.8] as CFDictionary);print(CGImageDestinationFinalize(q))}
