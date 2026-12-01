package org.tuyaserver.mobile;
public final class UiLayoutTest {
 public static void main(String[] args){
  if(UiLayout.columns(320,1)!=1||UiLayout.columns(360,1)!=2||UiLayout.columns(430,1)!=2||UiLayout.columns(720,1)!=3||UiLayout.columns(1080,1)!=4||UiLayout.columns(430,1.5f)!=1||UiLayout.columns(430,Float.NaN)!=1)throw new AssertionError("responsive columns");
  System.out.println("UI LAYOUT PASS: compact phones, regular phones, tablets and large text");
 }
}
