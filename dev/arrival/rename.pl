#!/usr/bin/env perl
# The rename map: reads text on standard input and writes it renamed. With -p the text is a
# path, and the folder `encrypted/` also becomes `model/`.
#
# The word is replaced only as a whole word: letters on either side keep it, so `nested`
# and `nesting` stay; `_`, `-`, `/`, `:` and digits count as boundaries, so `nest_core`,
# `NEST_OP`, `/var/lib/nest` and `in_nests_group` all map.
use strict;
use warnings;

my $path = @ARGV && $ARGV[0] eq '-p';
local $/;
my $text = <STDIN>;
$text =~ s/\b(crate|nest)::encrypted\b/$1::model/g;
$text =~ s{(?<![A-Za-z])encrypted/}{model/}g if $path;
$text =~ s/(?<![A-Za-z])nest(s?)(?![A-Za-z])/drydock$1/g;
$text =~ s/(?<![A-Za-z])Nest(s?)(?![A-Za-z])/Drydock$1/g;
$text =~ s/(?<![A-Za-z])NEST(S?)(?![A-Za-z])/DRYDOCK$1/g;
print $text;
