#!/usr/bin/perl
# A small service: waits for the database and the broker, then answers each line on port 8080.
use strict; use warnings; use IO::Socket::INET;
$| = 1;
my $name = $ENV{SVC_NAME} || 'svc';
for my $dep (split / /, $ENV{DEPS} || '') {
  until (IO::Socket::INET->new(PeerAddr => $dep, Timeout => 2)) { sleep 1; }
  print "$name: $dep answers\n";
}
my $l = IO::Socket::INET->new(LocalAddr => '0.0.0.0:8080', Listen => 16, ReuseAddr => 1) or die "listen: $!";
print "$name: listening on 8080\n";
while (my $c = $l->accept) {
  while (my $line = <$c>) { chomp $line; print $c "$name ok $line\n"; }
  close $c;
}
