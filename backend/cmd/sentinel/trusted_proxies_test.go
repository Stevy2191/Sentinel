package main

import (
	"net"
	"reflect"
	"testing"
)

func TestNetworksOf(t *testing.T) {
	mk := func(cidr string) net.Addr {
		ip, n, err := net.ParseCIDR(cidr)
		if err != nil {
			t.Fatal(err)
		}
		return &net.IPNet{IP: ip, Mask: n.Mask}
	}
	got := networksOf([]net.Addr{
		mk("127.0.0.1/8"),   // loopback: skipped
		mk("172.18.0.3/16"), // compose network
		mk("172.18.0.9/16"), // same network twice
		mk("fe80::1/64"),    // link-local: skipped
		mk("fd00:1::5/64"),  // IPv6 network
	})
	want := []string{"172.18.0.0/16", "fd00:1::/64"}
	if !reflect.DeepEqual(got, want) {
		t.Fatalf("networksOf = %v, want %v", got, want)
	}
}

func TestTrustedProxiesEnvWins(t *testing.T) {
	t.Setenv("TRUSTED_PROXIES", " 10.9.8.7/32 , 192.0.2.1 ")
	if got := resolveTrustedProxies(); !reflect.DeepEqual(got, []string{"10.9.8.7/32", "192.0.2.1"}) {
		t.Fatalf("got %v", got)
	}
}
