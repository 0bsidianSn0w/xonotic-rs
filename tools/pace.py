import sys
t=[float(x) for x in open(sys.argv[1])];t=[x for x in t if t[-1]-20<x<t[-1]-3]
d=sorted((b-a)*1000 for a,b in zip(t,t[1:]));n=len(d);m=sum(d)/n
print(sys.argv[1].split('/')[-1],'frames',n,'mean %.3fms sd %.3f p1 %.3f p50 %.3f p99 %.3f p99.9 %.3f max %.2f'%(m,(sum((x-m)**2 for x in d)/n)**.5,d[n//100],d[n//2],d[n*99//100],d[n*999//1000],d[-1]))
