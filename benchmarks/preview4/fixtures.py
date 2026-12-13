"""Run in a directory containing podcast.wav. FFmpeg 7.1.1 on PATH."""
import subprocess as sp

def create(*args):
    sp.run(['ffmpeg','-nostdin','-n','-loglevel','error',*args],check=True)

create('-i','podcast.wav','-t','45','-af','aeval=0.7*val(0)+0.08*sin(2*PI*60*t)','-ar','48000','-ac','1','-c:a','pcm_s16le','hum.wav')
create('-f','lavfi','-i','testsrc2=size=320x180:rate=25:duration=1200',
       '-f','lavfi','-i','aevalsrc=0.22*sin(2*PI*(260*t+0.39*t*t))+0.08*sin(2*PI*1037*t):d=1200:s=48000',
       '-vf',"drawbox=x=0:y=0:w=320:h=38:color=black:t=fill,drawtext=text='%{pts\\:hms}':x=12:y=6:fontsize=24:fontcolor=white",
       '-g','100','-pix_fmt','yuv420p','-c:v','libx264','-preset','veryfast','-crf','27','-c:a','aac','-b:a','96k','long.mp4')
