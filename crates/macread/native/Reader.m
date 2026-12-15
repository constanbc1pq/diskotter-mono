// One open per XPC connection. No path, shell, write, file creation, mount
// or device-control interface is exported. The read protocol is sector aligned.
#import <Foundation/Foundation.h>
#import <DiskArbitration/DiskArbitration.h>
#import <IOKit/IOKitLib.h>
#import <AppKit/AppKit.h>
#import <ServiceManagement/ServiceManagement.h>
#import <sys/disk.h>
#import <sys/stat.h>
#import <sys/mount.h>
#import <stdatomic.h>
#import <fcntl.h>
#import <unistd.h>
#ifndef OTTER_TEAM
#define OTTER_TEAM ""
#endif
static NSString *const label=@"app.diskotter.reader";
static NSString *const team=@OTTER_TEAM;
static _Atomic uint64_t generation=1;
static _Atomic uint64_t appearances=0;
static void arrived(DADiskRef d,void *ctx){atomic_fetch_add(&appearances,1);}
uint64_t otter_arrivals(void){return atomic_load(&appearances);}
static DASessionRef session;
static dispatch_queue_t observer;
static void changed(DADiskRef disk, CFArrayRef keys, void *ctx){atomic_fetch_add(&generation,1);}
static void gone(DADiskRef disk,void *ctx){atomic_fetch_add(&generation,1);}
uint64_t otter_epoch(void){
 static dispatch_once_t once;
 dispatch_once(&once,^{
  session=DASessionCreate(NULL);
  if(!session)return;
  observer=dispatch_queue_create("app.diskotter.watch",DISPATCH_QUEUE_SERIAL);
  NSArray *watch=@[(__bridge NSString*)kDADiskDescriptionVolumePathKey,(__bridge NSString*)kDADiskDescriptionVolumeNameKey,(__bridge NSString*)kDADiskDescriptionMediaSizeKey];
  DARegisterDiskDescriptionChangedCallback(session,NULL,(__bridge CFArrayRef)watch,changed,NULL);
  DARegisterDiskAppearedCallback(session,NULL,arrived,NULL);
  DARegisterDiskDisappearedCallback(session,NULL,gone,NULL);
  DASessionSetDispatchQueue(session,observer);
#ifndef OTTER_SERVICE
  [NSWorkspace.sharedWorkspace.notificationCenter addObserverForName:NSWorkspaceWillSleepNotification object:nil queue:nil usingBlock:^(NSNotification *n){atomic_fetch_add(&generation,1);}];
#endif
 });
 return session?atomic_load(&generation):0;
}
static NSString *requirement(NSString *identifier){
 return [NSString stringWithFormat:@"anchor apple generic and identifier \"%@\" and certificate leaf[subject.OU] = \"%@\"",identifier,team];
}
static NSDictionary *describe(NSString *name){
 if(!otter_epoch()||!name||name.length>32||
    [name rangeOfString:@"^disk[0-9]+(s[0-9]+)?$" options:NSRegularExpressionSearch].location==NSNotFound)return nil;
 DADiskRef disk=DADiskCreateFromBSDName(NULL,session,name.UTF8String);
 if(!disk)return nil;
 DADiskRef whole=DADiskCopyWholeDisk(disk);
 io_service_t media=DADiskCopyIOMedia(disk);
 NSDictionary *info=CFBridgingRelease(DADiskCopyDescription(disk));
 CFRelease(disk);
 if(!whole||!media){if(whole)CFRelease(whole);if(media)IOObjectRelease(media);return nil;}
 NSDictionary *top=CFBridgingRelease(DADiskCopyDescription(whole));
 const char *bsd=DADiskGetBSDName(whole);
 NSString *parent=bsd?[NSString stringWithUTF8String:bsd]:nil;
 CFRelease(whole);
 uint64_t identity=0;
 IORegistryEntryGetRegistryEntryID(media,&identity);
 NSNumber *base=CFBridgingRelease(IORegistryEntryCreateCFProperty(media,CFSTR("Base"),NULL,0));
 IOObjectRelease(media);
 #define KEY(k) ((__bridge NSString*)kDADiskDescription##k##Key)
 NSNumber *internal=top[KEY(DeviceInternal)],*bytes=info[KEY(MediaSize)],*bs=info[KEY(MediaBlockSize)];
 NSString *bus=top[KEY(DeviceProtocol)];
 if(!base&&[name isEqual:parent])base=@0;
 if(!parent||!identity||!internal||internal.boolValue||![top[KEY(MediaWhole)] boolValue]||
    !base||!bytes||bytes.longLongValue<=0||![(@[@"USB",@"Thunderbolt",@"Secure Digital",@"SD",@"PCI-Express",@"SATA"]) containsObject:bus]||
    ![info[KEY(MediaBSDName)] isEqualToString:name]||
    (bs.intValue!=512&&bs.intValue!=4096)||bytes.unsignedLongLongValue%bs.unsignedIntValue)return nil;
 if(![parent isEqualToString:name]&&![name hasPrefix:[parent stringByAppendingString:@"s"]])return nil;
 return @{@"name":name,@"whole":parent,@"entry":@(identity),@"bytes":bytes,@"sector":bs,@"base":base,
          @"model":top[KEY(MediaName)]?:@"External media",@"bus":bus};
}
@protocol OtterReading
-(void)begin:(NSString *)device entry:(uint64_t)identity size:(uint64_t)size reply:(void (^)(BOOL))reply;
-(void)fetch:(uint64_t)offset length:(uint32_t)n reply:(void (^)(NSData *))reply;
@end

@interface OtterReader:NSObject<OtterReading>
@end
@implementation OtterReader{
 int fd;
 uint64_t stamp,total;
 uint32_t sector;
 BOOL used;
}
-(instancetype)init{if((self=[super init]))fd=-1;return self;}
-(void)dealloc{if(fd>=0)close(fd);}
-(void)begin:(NSString *)name entry:(uint64_t)identity size:(uint64_t)size reply:(void (^)(BOOL))reply{
 @synchronized(self){
  if(used){reply(NO);return;}
  used=YES;
  stamp=otter_epoch();
  NSDictionary *before=describe(name);
  if(!before||[before[@"entry"] unsignedLongLongValue]!=identity||[before[@"bytes"] unsignedLongLongValue]!=size){reply(NO);return;}
  NSString *node=[@"/dev/r" stringByAppendingString:name];
  int f=open(node.fileSystemRepresentation,O_RDONLY|O_CLOEXEC|O_NOFOLLOW);
  if(f<0){reply(NO);return;}
  struct stat st={0};
  uint64_t blocks=0;
  if(fstat(f,&st)||!S_ISCHR(st.st_mode)||ioctl(f,DKIOCGETBLOCKSIZE,&sector)||ioctl(f,DKIOCGETBLOCKCOUNT,&blocks)||
     sector!=[before[@"sector"] unsignedIntValue]||blocks!=size/sector||
     ![before isEqual:describe(name)]||stamp!=otter_epoch()){close(f);reply(NO);return;}
  total=size;fd=f;reply(YES);
 }
}
-(void)fetch:(uint64_t)offset length:(uint32_t)n reply:(void (^)(NSData *))reply{
 @synchronized(self){
  if(fd<0||stamp!=otter_epoch()||n==0||n>1048576+8192||offset>total||n>total-offset||
     offset%sector||n%sector){reply(nil);return;}
  void *buf=NULL;
  if(posix_memalign(&buf,sector,n)){reply(nil);return;}
  ssize_t got=pread(fd,buf,n,(off_t)offset);
  if(got!=n||stamp!=otter_epoch()){free(buf);close(fd);fd=-1;reply(nil);return;}
  reply([NSData dataWithBytesNoCopy:buf length:n freeWhenDone:YES]);
 }
}
@end

#ifdef OTTER_SERVICE
@interface Delegate:NSObject<NSXPCListenerDelegate>
@end
@implementation Delegate
-(BOOL)listener:(NSXPCListener *)listener shouldAcceptNewConnection:(NSXPCConnection *)connection{
 if(team.length!=10||connection.effectiveUserIdentifier==0)return NO;
 [connection setCodeSigningRequirement:requirement(@"app.diskotter.desktop")];
 connection.exportedInterface=[NSXPCInterface interfaceWithProtocol:@protocol(OtterReading)];
 connection.exportedObject=[OtterReader new];
 [connection resume];
 return YES;
}
@end
int main(void){
 @autoreleasepool{
  if(team.length!=10)return 1;
  NSXPCListener *l=[[NSXPCListener alloc] initWithMachServiceName:label];
  __attribute__((objc_precise_lifetime)) Delegate *delegate=[Delegate new];
  [l setConnectionCodeSigningRequirement:requirement(@"app.diskotter.desktop")];
  l.delegate=delegate;[l resume];[[NSRunLoop currentRunLoop] run];
  [l invalidate];(void)delegate;
 }
 return 0;
}
#else
@interface OtterClient:NSObject
@property(nonatomic,strong) NSXPCConnection *connection;
@property(nonatomic,strong) id<OtterReading> peer;
@end
@implementation OtterClient
-(void)dealloc{[_connection invalidate];}
@end
// Only match the private mount itself, never its backing filesystem.
int otter_snapshot_mount(const char *dir){
 struct statfs info={0};
 return dir && !statfs(dir,&info) && !strcmp(dir,info.f_mntonname) &&
        !strcmp(info.f_fstypename,"apfs") && (info.f_flags & MNT_RDONLY)!=0;
}
int otter_prefers_chinese(void){
 @autoreleasepool{
    NSString *primary=NSLocale.preferredLanguages.firstObject.lowercaseString;
    return [primary isEqualToString:@"zh"]||[primary hasPrefix:@"zh-"];
 }
}
int otter_registration(int action){
 @autoreleasepool{
  if(@available(macOS 13.0,*)){
   if(team.length!=10)return -1;
   SMAppService *service=[SMAppService daemonServiceWithPlistName:@"app.diskotter.reader.plist"];
   if(action==1&&![service registerAndReturnError:nil])return -2;
   if(action==2&&![service unregisterAndReturnError:nil])return -2;
   return (int)service.status;
  }
  return -1;
 }
}
int otter_info(const char *bsd,uint8_t *buf,size_t cap){
 @autoreleasepool{
  NSDictionary *v=describe([NSString stringWithUTF8String:bsd]);
  if(!v)return 0;
  NSData *data=[NSJSONSerialization dataWithJSONObject:v options:0 error:nil];
  if(!data||data.length>cap)return 0;
  memcpy(buf,data.bytes,data.length);return (int)data.length;
 }
}
void *otter_open(const char *bsd,uint64_t entry,uint64_t size){
 @autoreleasepool{
  NSString *name=[NSString stringWithUTF8String:bsd];
  OtterClient *c=[OtterClient new];
  if(@available(macOS 13.0,*)){
   if(team.length==10&&otter_registration(0)==SMAppServiceStatusEnabled){
    c.connection=[[NSXPCConnection alloc] initWithMachServiceName:label options:NSXPCConnectionPrivileged];
    [c.connection setCodeSigningRequirement:requirement(label)];
    c.connection.remoteObjectInterface=[NSXPCInterface interfaceWithProtocol:@protocol(OtterReading)];
    [c.connection resume];
    c.peer=[c.connection remoteObjectProxyWithErrorHandler:^(NSError *e){}];
   }
  }
  if(!c.peer)c.peer=[OtterReader new];
  dispatch_semaphore_t done=dispatch_semaphore_create(0);
  __block BOOL ok=NO;
  [c.peer begin:name entry:entry size:size reply:^(BOOL yes){ok=yes;dispatch_semaphore_signal(done);}];
  if(dispatch_semaphore_wait(done,dispatch_time(DISPATCH_TIME_NOW,10*NSEC_PER_SEC))||!ok)return NULL;
  return (void*)CFBridgingRetain(c);
 }
}
int otter_read(void *handle,uint64_t offset,uint32_t length,uint8_t *buf){
 @autoreleasepool{
  OtterClient *c=(__bridge OtterClient*)handle;
  dispatch_semaphore_t done=dispatch_semaphore_create(0);
  __block NSData *data=nil;
  [c.peer fetch:offset length:length reply:^(NSData *d){data=d;dispatch_semaphore_signal(done);}];
  if(dispatch_semaphore_wait(done,dispatch_time(DISPATCH_TIME_NOW,20*NSEC_PER_SEC))||!data||data.length!=length)return 0;
  memcpy(buf,data.bytes,length);return 1;
 }
}
void otter_close(void *handle){CFBridgingRelease(handle);}
#endif
