package netguard

import (
	"net"
	"testing"
)

func TestIsBlocked(t *testing.T) {
	cases := []struct {
		ip           string
		allowPrivate bool
		want         bool
	}{
		// Always blocked, whatever ALLOW_PRIVATE_NETWORK_TARGETS says.
		{"0.0.0.0", true, true},
		{"0.1.2.3", true, true},
		{"::", true, true},
		{"198.18.0.1", true, true},
		{"240.0.0.1", true, true},
		{"255.255.255.255", true, true},
		{"224.0.0.1", true, true},
		{"ff02::1", true, true},
		{"169.254.169.254", true, true},
		{"::ffff:169.254.169.254", true, true},
		{"fd00:ec2::254", true, true},
		{"64:ff9b::a9fe:a9fe", true, true}, // NAT64 form of 169.254.169.254
		{"64:ff9b::0:0", true, true},       // NAT64 form of 0.0.0.0

		// Private space: allowed by default, blocked when locked down.
		{"10.1.2.3", true, false},
		{"10.1.2.3", false, true},
		{"127.0.0.1", false, true},
		{"::ffff:127.0.0.1", false, true},
		{"100.64.0.1", true, false},
		{"100.64.0.1", false, true},
		{"64:ff9b::7f00:1", false, true}, // NAT64 form of 127.0.0.1
		{"64:ff9b::7f00:1", true, false},
		{"fe80::1", false, true},
		{"fd12::1", false, true},

		// Public addresses are never blocked.
		{"8.8.8.8", false, false},
		{"2606:4700::1111", false, false},
		{"64:ff9b::808:808", false, false}, // NAT64 form of 8.8.8.8
	}
	for _, c := range cases {
		if c.allowPrivate {
			t.Setenv("ALLOW_PRIVATE_NETWORK_TARGETS", "true")
		} else {
			t.Setenv("ALLOW_PRIVATE_NETWORK_TARGETS", "false")
		}
		ip := net.ParseIP(c.ip)
		if ip == nil {
			t.Fatalf("bad test address %q", c.ip)
		}
		if got := IsBlocked(ip); got != c.want {
			t.Errorf("IsBlocked(%s) with allowPrivate=%v = %v, want %v", c.ip, c.allowPrivate, got, c.want)
		}
	}
}

func TestIsBlockedNil(t *testing.T) {
	if !IsBlocked(nil) {
		t.Fatal("nil IP must be blocked")
	}
}

func TestDialControl(t *testing.T) {
	t.Setenv("ALLOW_PRIVATE_NETWORK_TARGETS", "true")
	if err := DialControl("tcp", "0.0.0.0:22", nil); err == nil {
		t.Error("dialing 0.0.0.0 must be refused")
	}
	if err := DialControl("tcp", "[::]:22", nil); err == nil {
		t.Error("dialing :: must be refused")
	}
	if err := DialControl("tcp", "10.0.0.5:443", nil); err != nil {
		t.Errorf("private target should be allowed by default: %v", err)
	}
	if err := DialControl("tcp", "not-an-ip:80", nil); err == nil {
		t.Error("unparseable address must be refused")
	}
}

func TestAllowPrivateTargetsDefault(t *testing.T) {
	t.Setenv("ALLOW_PRIVATE_NETWORK_TARGETS", "")
	if !AllowPrivateTargets() {
		t.Error("default must allow private targets")
	}
	t.Setenv("ALLOW_PRIVATE_NETWORK_TARGETS", "nonsense")
	if !AllowPrivateTargets() {
		t.Error("an unparseable value falls back to allowing private targets")
	}
}
